import { withSentry } from "@sentry/cloudflare"

import { sentrySampleRate } from "../app/sentry-config"
import {
  scrubSentryError,
  scrubSentrySpan,
  sentryDataCollection,
  sentryPrivacyIntegration,
} from "../app/sentry-privacy"
import { ADMIN_REPORTS_PAGE, CARD_REPORT_PATH } from "../domain/card-report"
import { DECKLOG_PATH } from "../domain/decklog"
import { priceCacheControl, priceKey, pricePath } from "../prices/paths"
import { verifyAccess } from "./access"
import { type AccountsEnv, isAccountsPath, serveAccounts } from "./accounts"
import {
  adminHeaders,
  type AdminReportEnv,
  allowsAdmin,
  isAdminPath,
  serveAdminReports,
} from "./admin-reports"
import { type CardReportEnv, submitCardReport } from "./card-report"
import { type DeckLogEnv, lookUpDeckLog } from "./decklog"

interface ObjectMetadata {
  httpEtag: string
  httpMetadata?: {
    contentType?: string
    contentEncoding?: string
    cacheControl?: string
  }
}

interface ReadObject extends ObjectMetadata {
  body: ReadableStream<Uint8Array>
}

// Structural binding types keep the Worker independent of browser and generated runtime globals.
interface Env extends AccountsEnv, AdminReportEnv, CardReportEnv, DeckLogEnv {
  ACCESS_AUD?: string
  SITE_ORIGIN?: string
  SVE_SITE_DEPLOY?: "dev" | "prod" | "local"
  SVE_SITE_COMMIT?: string
  SVE_SENTRY_PROD_SAMPLE_RATE?: string
  PREVIEW_BUCKET: {
    get(key: string): Promise<ReadObject | null>
    head(key: string): Promise<ObjectMetadata | null>
  }
  PRICE_PRIVATE_BUCKET?: Env["PREVIEW_BUCKET"]
  ASSETS: { fetch(request: Request): Promise<Response> }
}

interface Context {
  waitUntil(promise: Promise<unknown>): void
}

interface EdgeCache {
  match(request: Request): Promise<Response | undefined>
  put(request: Request, response: Response): Promise<void>
}

const PREFIX = "/cdn-preview/"
const INDEX = "snapshots/versions/index.json"
// Construction indexes sit beside the snapshot they were projected from and are create-only, so they cache like blobs.
const JSON_KEY =
  /^(?:snapshots\/(?:blobs|manifests)\/[0-9a-f]{64}\.json(?:\.br)?|construction\/[0-9a-f]{64}\/(?:jp|en)\.json)$/
const IMAGE_KEY = /^images\/(?:card_[sl]|art_s)\/([1-9][0-9]*)(?:-f([1-9][0-9]*))?\.webp$/
// Card-scanner files are named by their content hash; only the manifest that lists them changes.
const SCAN_MANIFEST = "scan/manifest.json"
const SCAN_FILE =
  /^scan\/(?:models\/[0-9a-f]{64}\.onnx|index\/[0-9a-f]{64}\.(?:i8|scale|hub|json))$/
// The interface art read from the bucket. Only these keys: the rest of `ui/` stays closed.
const UI_ART = new Set(["ui/card_back.webp", "ui/counter_chip_a.webp", "ui/counter_chip_b.webp"])
const BROWSER_CACHE_CONTROL = "X-Sve-Browser-Cache-Control"
const EDGE_CACHE_CONTROL = "public, max-age=31536000, immutable"
// Vite names its build output by content hash, so a reload need not revalidate these files.
const HASHED_ASSET = /^\/assets\/[A-Za-z0-9_.-]+-[A-Za-z0-9_-]{8}\.[a-z0-9]+$/
const HASHED_ASSET_CACHE_CONTROL = "private, max-age=31536000, immutable"

function positiveInteger(value: string | null): boolean {
  if (value === null) return false
  const number = Number(value)
  return Number.isSafeInteger(number) && number > 0 && String(number) === value
}

function allowedKey(key: string): boolean {
  // Public 2.0 keys need no decoding; rejecting escapes also rejects encoded separators and traversal.
  if (/[^a-z0-9_./-]/.test(key)) return false
  if (
    key === INDEX ||
    key === SCAN_MANIFEST ||
    UI_ART.has(key) ||
    JSON_KEY.test(key) ||
    SCAN_FILE.test(key)
  )
    return true
  const image = IMAGE_KEY.exec(key)
  return (
    image !== null &&
    positiveInteger(image[1] ?? null) &&
    (image[2] === undefined || positiveInteger(image[2]))
  )
}

function cacheControl(value: string | undefined): string {
  // The publisher owns cache policy; Access-protected responses must not enter shared caches.
  return value?.replace(/(^|,)(\s*)public(?=\s*(?:,|$))/gi, "$1$2private") ?? "private, no-cache"
}

function matchesEtag(condition: string | null, etag: string): boolean {
  if (condition === null) return false
  if (condition.trim() === "*") return true
  const tags = condition.matchAll(/(?:^|,)\s*(?:W\/)?("[^"]*")\s*(?=,|$)/g)
  return Array.from(tags).some((tag) => tag[1] === etag)
}

async function asset(request: Request, env: Env, pathname: string): Promise<Response> {
  const response = await env.ASSETS.fetch(request)
  if (response.status === 404) {
    if (pathname.startsWith("/assets/")) return failure(404)
    if (pathname === "/") return response
    if (request.method !== "GET" && request.method !== "HEAD") return failure(405)
    // With the binding's fallback disabled, only page requests can use the SPA shell.
    const shell = new URL(request.url)
    shell.pathname = "/"
    return page(await env.ASSETS.fetch(new Request(shell, request)))
  }
  if (!HASHED_ASSET.test(pathname) || (response.status !== 200 && response.status !== 304))
    return page(response)
  return withCacheControl(response, HASHED_ASSET_CACHE_CONTROL)
}

// Chromium loads a restored or reawakened tab from its HTTP cache without revalidating, so a
// cached page would start a build whose chunks a later deployment removed. Only no-store keeps
// the page out of that cache.
function page(response: Response): Response {
  if (!response.headers.get("Content-Type")?.startsWith("text/html")) return response
  return withCacheControl(response, "no-store")
}

function withCacheControl(response: Response, value: string): Response {
  const headers = new Headers(response.headers)
  headers.set("Cache-Control", value)
  return new Response(response.body, {
    status: response.status,
    statusText: response.statusText,
    headers,
  })
}

function failure(status: number): Response {
  const headers = new Headers({ "Cache-Control": "no-store" })
  if (status === 405) headers.set("Allow", "GET, HEAD")
  return new Response(null, { status, headers })
}

async function clientResponse(
  request: Request,
  body: ReadObject["body"] | null,
  headers: Headers,
): Promise<Response> {
  if (matchesEtag(request.headers.get("If-None-Match"), headers.get("ETag") ?? "")) {
    await body?.cancel()
    return new Response(null, { status: 304, headers })
  }
  if (request.method === "HEAD") {
    await body?.cancel()
    body = null
  }
  // R2 compressed siblings already contain wire bytes; Workers must not compress them again.
  const init: ResponseInit & { encodeBody: "manual" } = { headers, encodeBody: "manual" }
  return new Response(body, init)
}

async function servePrices(
  request: Request,
  pathname: string,
  bucket: Env["PRICE_PRIVATE_BUCKET"],
) {
  if (request.method !== "GET" && request.method !== "HEAD") return failure(405)
  const key = priceKey(pathname)
  if (bucket === undefined || key === undefined) return failure(404)
  try {
    const object = await (request.method === "HEAD" ? bucket.head(key) : bucket.get(key))
    if (object === null) return failure(404)
    const headers = new Headers({
      "Cache-Control": priceCacheControl(key),
      "Content-Type": "application/json",
      ETag: object.httpEtag,
    })
    const encoding = object.httpMetadata?.contentEncoding
    if (encoding !== undefined) headers.set("Content-Encoding", encoding)
    return await clientResponse(
      request,
      "body" in object ? (object.body as ReadObject["body"]) : null,
      headers,
    )
  } catch {
    return failure(502)
  }
}

async function store(cache: EdgeCache, key: Request, response: Response): Promise<void> {
  try {
    await cache.put(key, response)
  } catch {
    // A failed write only loses a future hit; release the tee branch so it stops buffering.
    await response.body?.cancel().catch(() => undefined)
  }
}

const worker = {
  async fetch(request: Request, env: Env, ctx: Context): Promise<Response> {
    const url = new URL(request.url)
    // Disabled aliases are also denied here if a deployment still exposes one.
    const developmentOrigin = "https://dev.svekit.app"
    if (url.origin !== (env.SITE_ORIGIN ?? developmentOrigin)) return failure(404)

    // URL.pathname normalizes dot segments; check the incoming spelling before that normalization.
    const pathname = /^https?:\/\/[^/?#]+([^?#]*)/.exec(request.url)?.[1] ?? ""
    if (isAdminPath(pathname) || isAdminPath(url.pathname)) {
      if (!(await allowsAdmin(request, env)))
        return new Response(null, { status: 404, headers: adminHeaders })
      if (pathname.startsWith("/api/admin/")) return serveAdminReports(request, url, env.DB, env)
      if (pathname !== ADMIN_REPORTS_PAGE && pathname !== `${ADMIN_REPORTS_PAGE}/`)
        return new Response(null, { status: 404, headers: adminHeaders })
      const response = await asset(request, env, pathname)
      const headers = new Headers(response.headers)
      for (const [key, value] of Object.entries(adminHeaders)) headers.set(key, value)
      return new Response(response.body, { status: response.status, headers })
    }
    const prices = pricePath(pathname) || pricePath(url.pathname)
    const preview =
      pathname === "/cdn-preview" ||
      pathname.startsWith(PREFIX) ||
      /^\/cdn-preview[%\\]/.test(pathname)
    const report = pathname === CARD_REPORT_PATH
    if (
      env.SVE_SITE_DEPLOY === "dev" &&
      (prices || preview || (report && request.method === "POST")) &&
      (await verifyAccess(request, env.ACCESS_TEAM_DOMAIN, env.ACCESS_AUD)) === null
    )
      return failure(404)

    if (prices) {
      if (url.origin !== developmentOrigin || env.SVE_SITE_DEPLOY === "prod") return failure(404)
      return servePrices(request, pathname, env.PRICE_PRIVATE_BUCKET)
    }
    if (isAccountsPath(pathname)) return serveAccounts(request, url, pathname, env.DB, env)
    if (report)
      return submitCardReport(request, env, env.DB, (promise) => {
        ctx.waitUntil(promise)
      })
    if (pathname.startsWith(`${DECKLOG_PATH}/`)) return lookUpDeckLog(request, env, pathname)
    if (!preview) return asset(request, env, pathname)
    if (url.origin !== developmentOrigin) return failure(404)
    if (request.method !== "GET" && request.method !== "HEAD") return failure(405)
    if (!pathname.startsWith(PREFIX)) return failure(404)
    const key = pathname.slice(PREFIX.length)
    if (!allowedKey(key)) return failure(404)

    try {
      let edgeCache: EdgeCache | undefined
      let cached: Response | undefined
      // Only immutable paths can share a GET entry across queries, cookies and HEAD requests.
      const immutable = JSON_KEY.test(key) || SCAN_FILE.test(key)
      const cacheKey = immutable ? new Request(`${url.origin}${PREFIX}${key}`) : null
      if (cacheKey !== null) {
        try {
          edgeCache = (globalThis as typeof globalThis & { caches: { default: EdgeCache } }).caches
            .default
          cached = await edgeCache.match(cacheKey)
        } catch {
          // Cache availability must not prevent authorized R2 reads (including behind Access).
          edgeCache = undefined
        }
      }
      if (cached !== undefined) {
        const headers = new Headers(cached.headers)
        headers.set("Cache-Control", headers.get(BROWSER_CACHE_CONTROL) ?? "private, no-cache")
        headers.delete(BROWSER_CACHE_CONTROL)
        return await clientResponse(request, cached.body, headers)
      }

      let object: ObjectMetadata | null
      let body: ReadObject["body"] | null = null
      if (request.method === "HEAD") {
        object = await env.PREVIEW_BUCKET.head(key)
      } else {
        const result = await env.PREVIEW_BUCKET.get(key)
        object = result
        body = result?.body ?? null
      }
      if (object === null) return failure(404)

      const headers = new Headers({
        ETag: object.httpEtag,
        "Cache-Control": cacheControl(object.httpMetadata?.cacheControl),
      })
      const metadata = object.httpMetadata
      if (metadata?.contentType !== undefined) headers.set("Content-Type", metadata.contentType)
      if (metadata?.contentEncoding !== undefined) {
        headers.set("Content-Encoding", metadata.contentEncoding)
      }
      const response = await clientResponse(request, body, headers)
      if (
        cacheKey !== null &&
        edgeCache !== undefined &&
        request.method === "GET" &&
        response.status === 200
      ) {
        const copy = response.clone()
        const cacheHeaders = new Headers(copy.headers)
        // Public policy exists only on the internal entry; every browser response stays private.
        cacheHeaders.set(BROWSER_CACHE_CONTROL, headers.get("Cache-Control") ?? "private, no-cache")
        cacheHeaders.set("Cache-Control", EDGE_CACHE_CONTROL)
        const init: ResponseInit & { encodeBody: "manual" } = {
          headers: cacheHeaders,
          encodeBody: "manual",
        }
        ctx.waitUntil(store(edgeCache, cacheKey, new Response(copy.body, init)))
      }
      return response
    } catch {
      return failure(502)
    }
  },
}

const monitoredWorker = withSentry(
  (env: Env) => ({
    dsn: "https://cf333f7328b21f559e73e011c02333b7@o4512521393340416.ingest.us.sentry.io/4512521432989696",
    ...(env.SVE_SITE_DEPLOY === undefined ? {} : { environment: env.SVE_SITE_DEPLOY }),
    ...(env.SVE_SITE_COMMIT === undefined ? {} : { release: env.SVE_SITE_COMMIT }),
    dataCollection: sentryDataCollection,
    sendClientReports: false,
    traceLifecycle: "stream",
    // Redact complete tokens and URLs before limiting diagnostic text.
    maxValueLength: 0,
    strictTraceContinuation: true,
    tracesSampleRate: sentrySampleRate(
      env.SVE_SITE_DEPLOY ?? "local",
      env.SVE_SENTRY_PROD_SAMPLE_RATE,
      "useDefault",
    ),
    tracePropagationTargets: [],
    integrations: (defaults) => [
      ...defaults.filter(({ name }) => !["Console"].includes(name)),
      sentryPrivacyIntegration,
    ],
    beforeSend: scrubSentryError,
    beforeSendSpan: scrubSentrySpan,
  }),
  { ...worker },
)

export default {
  fetch(request: Request, env: Env, ctx: Context): Promise<Response> {
    // Wrangler's local preview has no deploy-time release binding.
    const deployed = env.SVE_SITE_DEPLOY === "dev" || env.SVE_SITE_DEPLOY === "prod"
    return (deployed && env.SVE_SITE_COMMIT ? monitoredWorker : worker).fetch(request, env, ctx)
  },
}
