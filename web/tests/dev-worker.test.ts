// @vitest-environment node
import { generateKeyPairSync, sign } from "node:crypto"
import { readFileSync } from "node:fs"
import { brotliCompressSync } from "node:zlib"

import { parse } from "jsonc-parser"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { verifyAccess } from "../src/cloudflare/access"
import worker from "../src/cloudflare/worker"

type Env = Parameters<typeof worker.fetch>[1]
type Context = Parameters<typeof worker.fetch>[2]
type ReadObject = NonNullable<Awaited<ReturnType<Env["PREVIEW_BUCKET"]["get"]>>>
const HASH = "a".repeat(64)
const BLOB = `snapshots/blobs/${HASH}.json`
const INDEX = "snapshots/versions/index.json"
const SCAN_MANIFEST = "scan/manifest.json"
const UI_ART = ["ui/card_back.webp", "ui/counter_chip_a.webp", "ui/counter_chip_b.webp"]
const SCAN_FILES = [
  `scan/models/${HASH}.onnx`,
  `scan/index/${HASH}.i8`,
  `scan/index/${HASH}.scale`,
  `scan/index/${HASH}.hub`,
  `scan/index/${HASH}.json`,
]
const IMMUTABLE = "private, max-age=31536000, immutable"

function fixture(bytes: Uint8Array = new TextEncoder().encode('{"synthetic":true}')) {
  const cancel = vi.fn()
  const metadata: NonNullable<ReadObject["httpMetadata"]> = {
    contentType: "application/json; charset=utf-8",
    cacheControl: "public, max-age=31536000, immutable",
  }
  const object: ReadObject = {
    httpEtag: '"synthetic-etag"',
    httpMetadata: metadata,
    body: new ReadableStream({
      start(controller) {
        controller.enqueue(bytes)
        controller.close()
      },
      cancel,
    }),
  }
  const get = vi.fn<Env["PREVIEW_BUCKET"]["get"]>().mockResolvedValue(object)
  const head = vi.fn<Env["PREVIEW_BUCKET"]["head"]>().mockResolvedValue({
    httpEtag: object.httpEtag,
    httpMetadata: metadata,
  })
  const assets = vi
    .fn<Env["ASSETS"]["fetch"]>()
    .mockImplementation(() =>
      Promise.resolve(
        new Response("<html>Temporary page</html>", { headers: { "Content-Type": "text/html" } }),
      ),
    )
  const env: Env = { PREVIEW_BUCKET: { get, head }, ASSETS: { fetch: assets } }
  const pending: Promise<unknown>[] = []
  const ctx: Context = { waitUntil: (promise) => pending.push(promise) }
  const flush = () => Promise.all(pending)
  return { env, ctx, flush, object, metadata, get, head, assets, cancel }
}

function request(path: string, init?: RequestInit): Request {
  const url = `https://dev.svekit.app${path}`
  const result = new Request(url, init)
  // Retain adversarial spellings that the test runtime's Request constructor would normalize away.
  Object.defineProperty(result, "url", { value: url })
  return result
}

const entries = new Map<string, { bytes: ArrayBuffer; headers: Headers }>()
const edgeCache = {
  match: vi.fn((key: Request) => {
    const entry = entries.get(key.url)
    return Promise.resolve(
      entry === undefined
        ? undefined
        : new Response(entry.bytes.slice(0), { headers: entry.headers }),
    )
  }),
  put: vi.fn(async (key: Request, response: Response) => {
    if (
      key.method !== "GET" ||
      response.status !== 200 ||
      !response.headers.get("Cache-Control")?.startsWith("public,")
    ) {
      throw new Error("Uncacheable response")
    }
    entries.set(key.url, {
      bytes: await response.arrayBuffer(),
      headers: new Headers(response.headers),
    })
  }),
}

beforeEach(() => {
  entries.clear()
  edgeCache.match.mockClear()
  edgeCache.put.mockClear()
  vi.stubGlobal("caches", { default: edgeCache })
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe("Cloudflare Access on the development deployment", () => {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 })
  const unrelatedKey = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey
  const kid = "synthetic-access-key"
  const audience = "synthetic-app-audience"

  function accessFixture(team: string) {
    const f = fixture()
    const issuer = `https://${team}.cloudflareaccess.com`
    const env: Env = {
      ...f.env,
      SVE_SITE_DEPLOY: "dev",
      ACCESS_TEAM_DOMAIN: issuer,
      ACCESS_AUD: audience,
      PRICE_PRIVATE_BUCKET: f.env.PREVIEW_BUCKET,
    }
    const jwks = vi.fn<typeof fetch>().mockImplementation((url) => {
      if (url !== `${issuer}/cdn-cgi/access/certs`) throw new Error("Unexpected upstream")
      return Promise.resolve(
        Response.json({ keys: [{ ...publicKey.export({ format: "jwk" }), kid, alg: "RS256" }] }),
      )
    })
    vi.stubGlobal("fetch", jwks)

    function assertion(claims: object = {}, signingKey = privateKey) {
      const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url")
      const seconds = Math.floor(Date.now() / 1000)
      const payload = encode({
        iss: issuer,
        aud: [audience],
        nbf: seconds - 1,
        exp: seconds + 60,
        ...claims,
      })
      const message = `${encode({ kid, alg: "RS256" })}.${payload}`
      const signature = sign("RSA-SHA256", Buffer.from(message), signingKey).toString("base64url")
      return { "Cf-Access-Jwt-Assertion": `${message}.${signature}` }
    }

    return { ...f, env, assertion, jwks }
  }

  it.each([
    ["missing", undefined, undefined],
    ["bad signature", {}, unrelatedKey],
    ["different audience", { aud: ["other-app"] }, undefined],
    ["expired", { exp: 1 }, undefined],
    ["missing expiry", { exp: undefined }, undefined],
    ["different issuer", { iss: "https://other-team.cloudflareaccess.com" }, undefined],
    ["not yet valid", { nbf: 4_000_000_000 }, undefined],
    ["non-string email", { email: ["reader@example.test"] }, undefined],
  ])("returns an empty 404 for assertion case %s", async (_case, claims, signingKey) => {
    const f = accessFixture("sve-test")
    const headers = new Headers(claims === undefined ? undefined : f.assertion(claims, signingKey))
    const response = await worker.fetch(request(`/cdn-preview/${INDEX}`, { headers }), f.env, f.ctx)
    expect(response.status).toBe(404)
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(response.body).toBeNull()
    expect(f.get).not.toHaveBeenCalled()
  })

  it("requires the assertion before serving private prices or handling a report", async () => {
    const f = accessFixture("sve-service-test")
    const price = "/prices-private/v1/index.json"
    const report = "/api/card-reports"
    expect((await worker.fetch(request(price), f.env, f.ctx)).status).toBe(404)
    expect((await worker.fetch(request(report, { method: "POST" }), f.env, f.ctx)).status).toBe(404)
    expect(f.get).not.toHaveBeenCalled()
    expect(f.jwks).not.toHaveBeenCalled()

    const headers = f.assertion({ type: "app", sub: "", common_name: "synthetic-service" })
    const prices = await worker.fetch(request(price, { headers }), f.env, f.ctx)
    expect(prices.status).toBe(200)
    expect(await prices.json()).toEqual({ synthetic: true })
    // The card-report handler requires a JSON body after Access admits the request.
    expect(
      (await worker.fetch(request(report, { method: "POST", headers }), f.env, f.ctx)).status,
    ).toBe(415)
  })

  it("reuses the public keys and still authorizes a request before reading cached preview data", async () => {
    const f = accessFixture("sve-cache-test")
    const path = `/cdn-preview/${BLOB}`
    const headers = f.assertion({ type: "app", email: "reader@example.test" })
    expect((await worker.fetch(request(path, { headers }), f.env, f.ctx)).status).toBe(200)
    await f.flush()
    expect((await worker.fetch(request(path), f.env, f.ctx)).status).toBe(404)
    const preview = await worker.fetch(request(path, { headers }), f.env, f.ctx)
    expect(await preview.json()).toEqual({ synthetic: true })
    expect(f.get).toHaveBeenCalledTimes(1)
    expect(f.jwks).toHaveBeenCalledTimes(1)
  })

  it("fails closed while Access configuration is missing or its public keys are unavailable", async () => {
    const f = accessFixture("sve-unavailable-test")
    const preview = request(`/cdn-preview/${INDEX}`, { headers: f.assertion() })
    const unconfigured = { ...f.env, ACCESS_AUD: "" }
    expect((await worker.fetch(preview, unconfigured, f.ctx)).status).toBe(404)
    expect(f.jwks).not.toHaveBeenCalled()
    f.jwks.mockResolvedValueOnce(new Response(null, { status: 503 }))
    expect((await worker.fetch(preview, f.env, f.ctx)).status).toBe(404)
    expect(f.get).not.toHaveBeenCalled()
  })

  it("returns verified claims for each audience using the same team's keys", async () => {
    const f = accessFixture("sve-shared-test")
    const issuer = f.env.ACCESS_TEAM_DOMAIN
    const secondAudience = "synthetic-second-audience"
    const email = "reader@example.test"
    const secondEmail = "other-reader@example.test"
    const preview = request(`/cdn-preview/${INDEX}`, { headers: f.assertion({ email }) })
    const secondApp = request("/", {
      headers: f.assertion({ aud: [secondAudience], email: secondEmail }),
    })

    await expect(verifyAccess(preview, issuer, audience)).resolves.toMatchObject({
      aud: [audience],
      email,
    })
    await expect(verifyAccess(preview, issuer, secondAudience)).resolves.toBeNull()
    await expect(verifyAccess(secondApp, issuer, secondAudience)).resolves.toMatchObject({
      aud: [secondAudience],
      email: secondEmail,
    })
    expect(f.jwks).toHaveBeenCalledTimes(1)
  })
})

describe("development Worker", () => {
  it("sends a routed span and error through Sentry without private request data", async () => {
    const f = fixture()
    const contact = "private-report@example.test"
    const envelopeBodies: string[] = []
    vi.stubGlobal("fetch", async (_url: string, init: RequestInit) => {
      envelopeBodies.push(await new Response(init.body).text())
      return new Response(null, { status: 200 })
    })
    f.assets.mockRejectedValueOnce(new Error(contact))

    await expect(
      worker.fetch(
        request("/settings?code=private-code&state=private-state#private-fragment", {
          method: "POST",
          headers: {
            Cookie: "private-session",
            Authorization: "Bearer private-bearer",
            "CF-Access-Jwt-Assertion": "private-access",
          },
          body: JSON.stringify({ contact }),
        }),
        { ...f.env, SVE_SITE_DEPLOY: "dev", SVE_SITE_COMMIT: HASH },
        f.ctx,
      ),
    ).rejects.toThrow(contact)
    await f.flush()

    const payload = envelopeBodies.join("\n")
    expect(payload).toContain('"name":"POST /settings"')
    expect(payload).toContain('"type":"event"')
    expect(payload).toContain(`"release":"${HASH}"`)
    for (const secret of [
      "private-code",
      "private-state",
      "private-fragment",
      "private-session",
      "private-bearer",
      "private-access",
      contact,
    ]) {
      expect(payload).not.toContain(secret)
    }
  })

  it.each(["GET", "HEAD"])("refuses the publication inventory via %s", async (method) => {
    const f = fixture()
    const response = await worker.fetch(
      request("/cdn-preview/_publish/images.json", { method }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(404)
    expect(f.get).not.toHaveBeenCalled()
    expect(f.head).not.toHaveBeenCalled()
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.match).not.toHaveBeenCalled()
  })

  it.each([
    BLOB,
    `${BLOB}.br`,
    `snapshots/manifests/${HASH}.json`,
    `snapshots/manifests/${HASH}.json.br`,
    `construction/${HASH}/jp.json`,
    ...SCAN_FILES,
  ])("serves immutable %s from the edge after an R2 miss", async (key) => {
    const f = fixture()
    const first = await worker.fetch(
      request(`/cdn-preview/${key}?v=1`, { headers: { Cookie: "CF_Authorization=first" } }),
      f.env,
      f.ctx,
    )
    expect(first.status).toBe(200)
    expect(first.headers.get("Cache-Control")).toBe(IMMUTABLE)
    expect(await first.text()).toBe('{"synthetic":true}')
    expect(f.get).toHaveBeenCalledExactlyOnceWith(key)
    await f.flush()

    f.get.mockRejectedValue(new Error("R2 must not be needed for a hit"))
    const hit = await worker.fetch(
      request(`/cdn-preview/${key}?v=2`, {
        headers: { Cookie: "CF_Authorization=second", Range: "bytes=0-2" },
      }),
      f.env,
      f.ctx,
    )
    expect(hit.status).toBe(200)
    expect(await hit.text()).toBe('{"synthetic":true}')
    expect(hit.headers.get("Cache-Control")).toBe(IMMUTABLE)
    expect(hit.headers.get("Content-Type")).toBe("application/json; charset=utf-8")
    expect(hit.headers.get("ETag")).toBe('"synthetic-etag"')
    expect(hit.headers.get("X-Sve-Browser-Cache-Control")).toBeNull()
    expect(f.get).toHaveBeenCalledTimes(1)
    for (const [cacheRequest] of edgeCache.match.mock.calls) {
      expect(cacheRequest.url).toBe(`https://dev.svekit.app/cdn-preview/${key}`)
      expect(cacheRequest.method).toBe("GET")
      expect([...cacheRequest.headers]).toEqual([])
    }
  })

  it.each([
    INDEX,
    SCAN_MANIFEST,
    ...UI_ART,
    "images/card_l/20001.webp",
    "images/art_s/20001-f1.webp",
  ])("reads updated %s from R2 even with a version query", async (key) => {
    const f = fixture()
    f.get
      .mockResolvedValueOnce(f.object)
      .mockResolvedValueOnce(fixture(new TextEncoder().encode("updated")).object)
    const first = await worker.fetch(request(`/cdn-preview/${key}?v=1`), f.env, f.ctx)
    expect(await first.text()).toBe('{"synthetic":true}')
    await f.flush()
    const second = await worker.fetch(request(`/cdn-preview/${key}?v=1`), f.env, f.ctx)
    expect(await second.text()).toBe("updated")
    expect(f.get).toHaveBeenCalledTimes(2)
    expect(edgeCache.match).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each(["GET", "HEAD"])(
    "preserves conditions and compressed representations on cache hits (%s)",
    async (method) => {
      const json = '{"synthetic":true}'
      const variants = [
        { suffix: "", bytes: new TextEncoder().encode(json), encoding: undefined },
        { suffix: ".br", bytes: brotliCompressSync(json), encoding: "br" },
      ]
      for (const variant of variants) {
        const f = fixture(variant.bytes)
        if (variant.encoding !== undefined) f.metadata.contentEncoding = variant.encoding
        f.object.httpEtag = `"etag${variant.suffix}"`
        const first = await worker.fetch(
          request(`/cdn-preview/${BLOB}${variant.suffix}`),
          f.env,
          f.ctx,
        )
        await first.arrayBuffer()
        await f.flush()
      }

      const f = fixture()
      f.get.mockRejectedValue(new Error("unexpected R2 read"))
      f.head.mockRejectedValue(new Error("unexpected R2 metadata read"))
      const options = vi.fn()
      const OriginalResponse = Response
      vi.stubGlobal(
        "Response",
        class extends OriginalResponse {
          constructor(...args: ConstructorParameters<typeof OriginalResponse>) {
            super(...args)
            options(args[1])
          }
        },
      )
      for (const variant of variants) {
        for (const condition of [
          undefined,
          '"different"',
          `W/"etag${variant.suffix}"`,
          `"other", "etag${variant.suffix}"`,
          "*",
        ]) {
          const matches = condition !== undefined && condition !== '"different"'
          const response = await worker.fetch(
            request(`/cdn-preview/${BLOB}${variant.suffix}`, {
              method,
              headers: condition === undefined ? {} : { "If-None-Match": condition },
            }),
            f.env,
            f.ctx,
          )
          expect(response.status).toBe(matches ? 304 : 200)
          expect(response.headers.get("ETag")).toBe(`"etag${variant.suffix}"`)
          expect(response.headers.get("Content-Encoding")).toBe(variant.encoding ?? null)
          expect(response.headers.get("Cache-Control")).toBe(IMMUTABLE)
          if (matches || method === "HEAD") expect(response.body).toBeNull()
          else {
            expect(new Uint8Array(await response.arrayBuffer())).toEqual(
              new Uint8Array(variant.bytes),
            )
            expect(options).toHaveBeenLastCalledWith(
              expect.objectContaining({ encodeBody: "manual" }),
            )
          }
        }
      }
      expect(f.get).not.toHaveBeenCalled()
      expect(f.head).not.toHaveBeenCalled()
    },
  )

  it.each(["lookup", "write", "sync-write", "unavailable"])(
    "keeps serving R2 when the cache %s fails",
    async (operation) => {
      const f = fixture()
      if (operation === "lookup")
        edgeCache.match.mockRejectedValueOnce(new Error("cache unavailable"))
      if (operation === "write") edgeCache.put.mockRejectedValueOnce(new Error("cache unavailable"))
      if (operation === "sync-write") {
        edgeCache.put.mockImplementationOnce(() => {
          throw new Error("cache unavailable")
        })
      }
      if (operation === "unavailable") vi.stubGlobal("caches", undefined)
      const response = await worker.fetch(request(`/cdn-preview/${BLOB}`), f.env, f.ctx)
      expect(response.status).toBe(200)
      expect(await response.text()).toBe('{"synthetic":true}')
      expect(response.headers.get("Cache-Control")).toBe(IMMUTABLE)
      await expect(f.flush()).resolves.toBeDefined()
    },
  )

  it("returns the R2 response while waitUntil keeps the cache write pending", async () => {
    const f = fixture()
    const write = Promise.withResolvers<undefined>()
    edgeCache.put.mockImplementationOnce(() => write.promise)
    try {
      const response = await worker.fetch(request(`/cdn-preview/${BLOB}`), f.env, f.ctx)
      expect(await response.text()).toBe('{"synthetic":true}')
      const complete = vi.fn()
      const background = f.flush().then(complete)
      await Promise.resolve()
      expect(complete).not.toHaveBeenCalled()
      write.resolve(undefined)
      await background
      expect(complete).toHaveBeenCalledOnce()
    } finally {
      write.resolve(undefined)
    }
  })

  it.each(["POST", "PUT", "PATCH", "DELETE", "OPTIONS"])("rejects %s", async (method) => {
    const f = fixture()
    const response = await worker.fetch(request(`/cdn-preview/${INDEX}`, { method }), f.env, f.ctx)
    expect(response.status).toBe(405)
    expect(response.headers.get("Allow")).toBe("GET, HEAD")
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(await response.text()).toBe("")
    expect(f.get).not.toHaveBeenCalled()
    expect(f.head).not.toHaveBeenCalled()
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.match).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each([
    BLOB,
    `${BLOB}.br`,
    `snapshots/manifests/${HASH}.json`,
    `snapshots/manifests/${HASH}.json.br`,
    INDEX,
    `construction/${HASH}/jp.json`,
    `construction/${HASH}/en.json`,
    "images/card_s/20001.webp",
    "images/card_l/20001-f1.webp",
    "images/card_l/20001.webp",
    "images/art_s/20001-f2.webp",
    "images/art_s/9007199254740991.webp",
    SCAN_MANIFEST,
    ...SCAN_FILES,
    ...UI_ART,
  ])("reads only the public key %s", async (key) => {
    const f = fixture()
    const response = await worker.fetch(request(`/cdn-preview/${key}?v=3`), f.env, f.ctx)
    expect(response.status).toBe(200)
    expect(await response.text()).toBe('{"synthetic":true}')
    expect(f.get).toHaveBeenCalledExactlyOnceWith(key)
    expect(f.assets).not.toHaveBeenCalled()
  })

  it.each([
    "/cdn-preview",
    "/cdn-preview/",
    "/cdn-preview/coordination/snapshot-v2-writer.json",
    "/cdn-preview/private/inputs/example.json",
    "/cdn-preview/reports/example.json",
    "/cdn-preview/sources/example.webp",
    "/cdn-preview/snapshots/preview/current.json",
    "/cdn-preview/snapshots/versions/index.json.gz",
    `/cdn-preview/${BLOB}.gz`,
    `/cdn-preview/snapshots/manifests/${HASH}.json.gz`,
    "/cdn-preview/snapshots/versions/index.json/secret",
    "/cdn-preview/snapshots/blobs/private.json",
    `/cdn-preview/snapshots/manifests/${HASH}.json/private`,
    `/cdn-preview/snapshots/blobs/${HASH}.json.png`,
    `/cdn-preview/construction/${HASH}/zh.json`,
    `/cdn-preview/construction/${HASH}/jp.json.br`,
    "/cdn-preview/construction/private/jp.json",
    `/cdn-preview/construction/${HASH}/../${HASH}/jp.json`,
    "/cdn-preview/images/sha256/aa/example.webp",
    "/cdn-preview/images/card_x/20001.webp",
    "/cdn-preview/images/card_m/20001.webp",
    "/cdn-preview/images/card_back.webp",
    "/cdn-preview/ui/",
    "/cdn-preview/ui/card_back.png",
    "/cdn-preview/ui/card_back.webp.br",
    "/cdn-preview/ui/card_back.webp/private",
    "/cdn-preview/ui/logo.webp",
    "/cdn-preview/ui/counter_chip_c.webp",
    "/cdn-preview/ui/counter_chip_a.png",
    "/cdn-preview/images/counter_chip_a.webp",
    "/cdn-preview/ui/backs/card_back.webp",
    "/cdn-preview/ui/../ui/card_back.webp",
    "/cdn-preview/ui%2fcard_back.webp",
    "/cdn-preview/images/card_l/20001.png",
    "/cdn-preview/images/card_l/0.webp",
    "/cdn-preview/images/card_l/020001.webp",
    "/cdn-preview/images/card_l/20001-f0.webp",
    "/cdn-preview/images/card_l/20001-f01.webp",
    "/cdn-preview/images/card_l/9007199254740992.webp",
    "/cdn-preview/images/card_l/20001-f9007199254740992.webp",
    `/cdn-preview/snapshots/blobs/../blobs/${HASH}.json`,
    `/cdn-preview/snapshots/blobs/./${HASH}.json`,
    `/cdn-preview/snapshots/blobs//${HASH}.json`,
    `/cdn-preview/snapshots%2fblobs/${HASH}.json`,
    `/cdn-preview/snapshots%2Fblobs/${HASH}.json`,
    `/cdn-preview/snapshots%252fblobs/${HASH}.json`,
    `/cdn-preview/snapshots/blobs/%2e%2e/blobs/${HASH}.json`,
    `/cdn-preview/snapshots/blobs/%252e%252e/blobs/${HASH}.json`,
    `/cdn-preview/snapshots\\blobs/${HASH}.json`,
    `/cdn-preview/snapshots%5cblobs/${HASH}.json`,
    `/cdn-preview/snapshots/blobs/${HASH}.json%00`,
    `/cdn-preview/snapshots/blobs/${HASH}.json%`,
    `/cdn-preview/snapshots/blobs/${HASH}.json\n`,
    `/cdn-preview%2fsnapshots/blobs/${HASH}.json`,
    `/cdn-preview%252fsnapshots/blobs/${HASH}.json`,
    `/cdn-preview\\snapshots/blobs/${HASH}.json`,
    "/cdn-preview/scan/",
    "/cdn-preview/scan/manifest.json.br",
    "/cdn-preview/scan/manifest-old.json",
    "/cdn-preview/scan/release-v1/manifest.json",
    "/cdn-preview/scan/models/rec-1.onnx",
    `/cdn-preview/scan/models/${HASH}.onnx.br`,
    `/cdn-preview/scan/models/${HASH}.i8`,
    `/cdn-preview/scan/models/${HASH.toUpperCase()}.onnx`,
    `/cdn-preview/scan/models/${HASH.slice(1)}.onnx`,
    `/cdn-preview/scan/index/${HASH}.onnx`,
    `/cdn-preview/scan/index/${HASH}.bin`,
    `/cdn-preview/scan/index/jp/${HASH}.json`,
    `/cdn-preview/scan/index/../models/${HASH}.onnx`,
    `/cdn-preview/scan%2fmodels/${HASH}.onnx`,
    `/cdn-preview/scan/${HASH}.onnx`,
  ])("rejects the path %s without reading R2 or serving HTML", async (path) => {
    const f = fixture()
    const response = await worker.fetch(request(path), f.env, f.ctx)
    expect(response.status).toBe(404)
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(response.headers.get("Content-Type")).toBeNull()
    expect(await response.text()).toBe("")
    expect(f.get).not.toHaveBeenCalled()
    expect(f.head).not.toHaveBeenCalled()
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.match).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each(["GET", "HEAD"])("returns an empty 404 for missing objects (%s)", async (method) => {
    const f = fixture()
    f.get.mockResolvedValue(null)
    f.head.mockResolvedValue(null)
    const response = await worker.fetch(request(`/cdn-preview/${BLOB}`, { method }), f.env, f.ctx)
    expect(response.status).toBe(404)
    expect(await response.text()).toBe("")
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it("preserves Brotli bytes and metadata with manual encoding", async () => {
    const encoding = "br"
    const bytes = brotliCompressSync('{"synthetic":true}')
    const f = fixture(bytes)
    f.object.httpMetadata = { contentType: "application/json", contentEncoding: encoding }
    const options = vi.fn()
    const OriginalResponse = Response
    vi.stubGlobal(
      "Response",
      class extends OriginalResponse {
        constructor(...args: ConstructorParameters<typeof OriginalResponse>) {
          super(...args)
          options(args[1])
        }
      },
    )
    const response = await worker.fetch(request(`/cdn-preview/${BLOB}.br`), f.env, f.ctx)
    expect(response.status).toBe(200)
    expect(new Uint8Array(await response.arrayBuffer())).toEqual(new Uint8Array(bytes))
    expect(response.headers.get("Content-Type")).toBe("application/json")
    expect(response.headers.get("Content-Encoding")).toBe(encoding)
    expect(response.headers.get("ETag")).toBe('"synthetic-etag"')
    expect(options).toHaveBeenCalledWith(expect.objectContaining({ encodeBody: "manual" }))
  })

  it("does not invent absent metadata", async () => {
    const f = fixture()
    delete f.object.httpMetadata
    const response = await worker.fetch(request(`/cdn-preview/${BLOB}`), f.env, f.ctx)
    expect(response.headers.get("Content-Type")).toBeNull()
    expect(response.headers.get("Content-Encoding")).toBeNull()
    expect(response.headers.get("ETag")).toBe('"synthetic-etag"')
    expect(response.headers.get("Cache-Control")).toBe("private, no-cache")
  })

  it.each(['"synthetic-etag"', 'W/"synthetic-etag"', '"other", W/"synthetic-etag"', " * "])(
    "returns 304 for If-None-Match %s",
    async (condition) => {
      const f = fixture()
      const response = await worker.fetch(
        request(`/cdn-preview/${BLOB}`, {
          headers: { "If-None-Match": condition },
        }),
        f.env,
        f.ctx,
      )
      expect(response.status).toBe(304)
      expect(response.body).toBeNull()
      expect(response.headers.get("ETag")).toBe('"synthetic-etag"')
      expect(response.headers.get("Cache-Control")).toBe(IMMUTABLE)
      expect(await f.object.body.getReader().read()).toEqual({ done: true, value: undefined })
      expect(edgeCache.put).not.toHaveBeenCalled()
    },
  )

  it("matches opaque ETags containing commas", async () => {
    const f = fixture()
    f.object.httpEtag = '"one,two"'
    const response = await worker.fetch(
      request(`/cdn-preview/${BLOB}`, {
        headers: { "If-None-Match": '"other", W/"one,two"' },
      }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(304)
  })

  it.each(['"different"', "synthetic-etag", '"synthetic-etag"garbage'])(
    "returns the body for a nonmatching condition %s",
    async (condition) => {
      const f = fixture()
      const response = await worker.fetch(
        request(`/cdn-preview/${BLOB}`, {
          headers: { "If-None-Match": condition },
        }),
        f.env,
        f.ctx,
      )
      expect(response.status).toBe(200)
      expect(await response.text()).toBe('{"synthetic":true}')
    },
  )

  it.each([undefined, '"synthetic-etag"'])("HEAD uses only R2 metadata (%s)", async (condition) => {
    const f = fixture()
    const response = await worker.fetch(
      request(`/cdn-preview/${BLOB}`, {
        method: "HEAD",
        headers: condition === undefined ? {} : { "If-None-Match": condition },
      }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(condition === undefined ? 200 : 304)
    expect(response.body).toBeNull()
    expect(response.headers.get("ETag")).toBe('"synthetic-etag"')
    expect(response.headers.get("Content-Type")).toBe("application/json; charset=utf-8")
    expect(response.headers.get("Cache-Control")).toBe(IMMUTABLE)
    expect(f.head).toHaveBeenCalledExactlyOnceWith(BLOB)
    expect(f.get).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each([
    [BLOB, "public,max-age=31536000,immutable", "private,max-age=31536000,immutable"],
    [`snapshots/manifests/${HASH}.json.br`, "public, max-age=31536000, immutable", IMMUTABLE],
    [INDEX, "no-store", "no-store"],
    [
      "images/card_l/20001.webp?v=3",
      "public,max-age=86400,must-revalidate",
      "private,max-age=86400,must-revalidate",
    ],
    [
      "images/art_s/20001-f1.webp",
      "public,max-age=86400,must-revalidate",
      "private,max-age=86400,must-revalidate",
    ],
    [
      "images/card_l/20001.webp?v=invalid",
      "public,max-age=86400,must-revalidate",
      "private,max-age=86400,must-revalidate",
    ],
    [BLOB, "max-age=60, public, must-revalidate", "max-age=60, private, must-revalidate"],
    [BLOB, "PUBLIC , max-age=60", "private , max-age=60"],
    [BLOB, "private, no-cache", "private, no-cache"],
    [BLOB, 'max-age=60, x-public=1, note="public"', 'max-age=60, x-public=1, note="public"'],
    [BLOB, undefined, "private, no-cache"],
    ["images/card_l/20001.webp?v=3", undefined, "private, no-cache"],
    [INDEX, undefined, "private, no-cache"],
    [BLOB, "no-store", "no-store"],
    [INDEX, "public, max-age=60", "private, max-age=60"],
  ])("preserves the publisher cache policy for %s (%s)", async (key, cache, expected) => {
    const f = fixture()
    if (cache === undefined) delete f.metadata.cacheControl
    else f.metadata.cacheControl = cache
    const response = await worker.fetch(request(`/cdn-preview/${key}`), f.env, f.ctx)
    expect(response.status).toBe(200)
    expect(response.headers.get("Cache-Control")).toBe(expected)
    if (key.startsWith("snapshots/blobs/") || key.startsWith("snapshots/manifests/")) {
      await response.arrayBuffer()
      await f.flush()
      const hit = await worker.fetch(request(`/cdn-preview/${key}`), f.env, f.ctx)
      expect(hit.headers.get("Cache-Control")).toBe(expected)
      expect(hit.headers.get("X-Sve-Browser-Cache-Control")).toBeNull()
      expect(f.get).toHaveBeenCalledTimes(1)
    }
  })

  it.each(["HEAD", "GET"])(
    "preserves no-store for conditional index requests (%s)",
    async (method) => {
      const f = fixture()
      f.metadata.cacheControl = "no-store"
      const response = await worker.fetch(
        request(`/cdn-preview/${INDEX}`, {
          method,
          headers: { "If-None-Match": f.object.httpEtag },
        }),
        f.env,
        f.ctx,
      )
      expect(response.status).toBe(304)
      expect(response.headers.get("Cache-Control")).toBe("no-store")
    },
  )

  it("returns an empty uncached error when R2 fails", async () => {
    const f = fixture()
    f.get.mockRejectedValue(new Error("synthetic failure"))
    const response = await worker.fetch(request(`/cdn-preview/${BLOB}`), f.env, f.ctx)
    expect(response.status).toBe(502)
    expect(await response.text()).toBe("")
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each(["/", "/cards", "/decks", "/play", "/cdn-preview-info"])(
    "delegates %s to assets",
    async (path) => {
      const f = fixture()
      const req = request(path)
      const response = await worker.fetch(req, f.env, f.ctx)
      expect(response.headers.get("Content-Type")).toBe("text/html")
      expect(response.headers.get("Cache-Control")).toBe("no-store")
      expect(f.assets).toHaveBeenCalledExactlyOnceWith(req)
      expect(f.get).not.toHaveBeenCalled()
    },
  )

  it.each([200, 304])("marks hashed build output immutable (%i)", async (status) => {
    const f = fixture()
    f.assets.mockResolvedValue(
      new Response(status === 200 ? "export {}" : null, {
        status,
        headers: { "Content-Type": "text/javascript", "Cache-Control": "public, max-age=0" },
      }),
    )
    const response = await worker.fetch(request("/assets/index-B0oVQuOp.js"), f.env, f.ctx)
    expect(response.status).toBe(status)
    expect(response.headers.get("Cache-Control")).toBe("private, max-age=31536000, immutable")
    expect(response.headers.get("Content-Type")).toBe("text/javascript")
  })

  it.each(["/theme-boot.js", "/image-sw.js", "/assets/notes.js"])(
    "leaves %s revalidating when it is not a hashed file",
    async (path) => {
      const f = fixture()
      f.assets.mockResolvedValue(
        new Response("x", {
          headers: {
            "Content-Type": "text/javascript",
            "Cache-Control": "public, max-age=0, must-revalidate",
          },
        }),
      )
      const response = await worker.fetch(request(path), f.env, f.ctx)
      expect(response.headers.get("Cache-Control")).toBe("public, max-age=0, must-revalidate")
    },
  )

  it("keeps the body and other headers of a pinned file", async () => {
    const f = fixture()
    f.assets.mockResolvedValue(
      new Response("body{}", {
        headers: {
          "Content-Type": "text/css",
          "Content-Encoding": "br",
          ETag: '"abc"',
          "Cache-Control": "public, max-age=0",
        },
      }),
    )
    const response = await worker.fetch(request("/assets/index-DZgCgIGp.css"), f.env, f.ctx)
    expect(await response.text()).toBe("body{}")
    expect(response.headers.get("Content-Encoding")).toBe("br")
    expect(response.headers.get("ETag")).toBe('"abc"')
    expect(response.headers.get("Cache-Control")).toBe("private, max-age=31536000, immutable")
  })

  it("passes a partial response through unchanged", async () => {
    const f = fixture()
    f.assets.mockResolvedValue(
      new Response("ab", {
        status: 206,
        headers: { "Content-Type": "font/woff2", "Cache-Control": "public, max-age=0" },
      }),
    )
    const response = await worker.fetch(
      request("/assets/ibm-plex-sans-latin-400-normal-CDDApCn2.woff2", {
        headers: { Range: "bytes=0-1" },
      }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(206)
    expect(response.headers.get("Cache-Control")).toBe("public, max-age=0")
  })

  it.each(["/assets/index-B0oVQuOp.js", "/assets/missing.css"])(
    "returns an uncached 404 for missing build output at %s",
    async (path) => {
      const f = fixture()
      f.assets.mockResolvedValueOnce(new Response(null, { status: 404 }))
      const response = await worker.fetch(request(path), f.env, f.ctx)
      expect(response.status).toBe(404)
      expect(response.headers.get("Cache-Control")).toBe("no-store")
      expect(await response.text()).toBe("")
    },
  )

  it("serves the SPA shell for a deep link with the shell's conditional request", async () => {
    const f = fixture()
    f.assets.mockImplementation((req) =>
      Promise.resolve(
        new URL(req.url).pathname === "/" && req.headers.get("If-None-Match") === '"shell"'
          ? new Response(null, {
              status: 304,
              headers: {
                ETag: '"shell"',
                "Content-Type": "text/html; charset=utf-8",
                "Cache-Control": "public, max-age=0, must-revalidate",
              },
            })
          : new Response(null, { status: 404 }),
      ),
    )
    const response = await worker.fetch(
      request("/rules?edition=jp", { headers: { "If-None-Match": '"shell"' } }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(304)
    expect(response.headers.get("ETag")).toBe('"shell"')
    expect(response.headers.get("Cache-Control")).toBe("no-store")
  })

  it("keeps pages out of the browser's HTTP cache", async () => {
    // A tab Chromium restores loads its page from that cache without asking the Worker.
    const f = fixture()
    f.assets.mockResolvedValue(
      new Response("<html>shell</html>", {
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "public, max-age=0, must-revalidate",
          ETag: '"shell"',
        },
      }),
    )
    const response = await worker.fetch(request("/"), f.env, f.ctx)
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(response.headers.get("ETag")).toBe('"shell"')
    expect(await response.text()).toBe("<html>shell</html>")
  })

  it("returns a method error for a request with a body to a missing page", async () => {
    const f = fixture()
    f.assets.mockImplementation(async (req) => {
      await req.text()
      return new Response(null, { status: 404 })
    })
    const response = await worker.fetch(
      request("/rules", { method: "POST", body: "synthetic" }),
      f.env,
      f.ctx,
    )
    expect(response.status).toBe(405)
    expect(response.headers.get("Allow")).toBe("GET, HEAD")
  })

  it.each([
    "https://old.workers.dev/",
    `https://old.workers.dev/cdn-preview/${INDEX}`,
    "http://dev.svekit.app/",
    "https://dev.svekit.app:8443/",
  ])("denies other origins on %s", async (url) => {
    const f = fixture()
    const response = await worker.fetch(new Request(url), f.env, f.ctx)
    expect(response.status).toBe(404)
    expect(f.get).not.toHaveBeenCalled()
    expect(f.assets).not.toHaveBeenCalled()
    expect(edgeCache.match).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it("keeps all routes behind the Worker and disables unprotected platform URLs", () => {
    const config: unknown = parse(
      readFileSync(new URL("../wrangler.dev.jsonc", import.meta.url), "utf8"),
    )
    expect(config).toMatchObject({
      name: "svekit-web-dev",
      main: "src/cloudflare/worker.ts",
      workers_dev: false,
      preview_urls: false,
      routes: [{ pattern: "dev.svekit.app", custom_domain: true }],
      vars: { SVE_SITE_DEPLOY: "dev" },
      r2_buckets: [
        { binding: "PREVIEW_BUCKET", bucket_name: "svekit-dev" },
        { binding: "PRICE_PRIVATE_BUCKET", bucket_name: "svekit-prices-private" },
      ],
      observability: { enabled: true },
      assets: {
        directory: "./dist",
        binding: "ASSETS",
        not_found_handling: "none",
        run_worker_first: true,
      },
    })
    expect(config).not.toHaveProperty("account_id")
  })
})

describe("private prices", () => {
  it.each([
    ["v1/index.json", "private, max-age=300, must-revalidate"],
    ["v1/latest/bp01." + HASH + ".json", "private, max-age=86400, immutable"],
    ["v1/history/bp01/2026-02." + HASH + ".json", "private, max-age=86400, immutable"],
    ["v1/shops." + HASH + ".json", "private, max-age=86400, immutable"],
  ])(
    "reads %s with its own cache headers and skips the shared cache",
    async (key, cacheControl) => {
      const f = fixture()
      const priceBucket = {
        get: vi.fn<Env["PREVIEW_BUCKET"]["get"]>().mockResolvedValue(f.object),
        head: f.head,
      }
      const env = { ...f.env, PRICE_PRIVATE_BUCKET: priceBucket }
      const response = await worker.fetch(request("/prices-private/" + key), env, f.ctx)
      expect(response.status).toBe(200)
      expect(response.headers.get("Cache-Control")).toBe(cacheControl)
      expect(response.headers.get("Content-Type")).toBe("application/json")
      expect(await response.json()).toEqual({ synthetic: true })
      const head = await worker.fetch(
        request("/prices-private/" + key, { method: "HEAD" }),
        env,
        f.ctx,
      )
      expect(head.status).toBe(200)
      expect(head.body).toBeNull()
      const notModified = await worker.fetch(
        request("/prices-private/" + key, {
          method: "HEAD",
          headers: { "If-None-Match": f.object.httpEtag },
        }),
        env,
        f.ctx,
      )
      expect(notModified.status).toBe(304)
      expect(notModified.headers.get("Cache-Control")).toBe(cacheControl)
      expect(priceBucket.get).toHaveBeenCalledExactlyOnceWith(key)
      expect(priceBucket.head).toHaveBeenCalledWith(key)
      expect(f.get).not.toHaveBeenCalled()
      expect(f.assets).not.toHaveBeenCalled()
      expect(edgeCache.match).not.toHaveBeenCalled()
      expect(edgeCache.put).not.toHaveBeenCalled()
    },
  )

  it("serves the original Brotli bytes, including metadata on HEAD and 304", async () => {
    const bytes = brotliCompressSync('{"synthetic":true}')
    const f = fixture(bytes)
    f.metadata.contentEncoding = "br"
    const conditional = fixture(bytes)
    conditional.metadata.contentEncoding = "br"
    f.get.mockResolvedValueOnce(f.object).mockResolvedValueOnce(conditional.object)
    const options = vi.fn()
    const OriginalResponse = Response
    vi.stubGlobal(
      "Response",
      class extends OriginalResponse {
        constructor(...args: ConstructorParameters<typeof OriginalResponse>) {
          super(...args)
          options(args[1])
        }
      },
    )

    const path = "/prices-private/v1/index.json"
    const env = { ...f.env, PRICE_PRIVATE_BUCKET: { get: f.get, head: f.head } }
    const originalIdentity = { "Accept-Encoding": "identity" }
    const response = await worker.fetch(request(path, { headers: originalIdentity }), env, f.ctx)
    expect(response.status).toBe(200)
    expect(response.headers.get("Content-Encoding")).toBe("br")
    expect(new Uint8Array(await response.arrayBuffer())).toEqual(new Uint8Array(bytes))
    expect(options).toHaveBeenCalledWith(expect.objectContaining({ encodeBody: "manual" }))

    const head = await worker.fetch(
      request(path, { method: "HEAD", headers: originalIdentity }),
      env,
      f.ctx,
    )
    expect(head.status).toBe(200)
    expect(head.headers.get("Content-Encoding")).toBe("br")
    expect(head.body).toBeNull()
    for (const method of ["GET", "HEAD"]) {
      const notModified = await worker.fetch(
        request(path, {
          method,
          headers: { ...originalIdentity, "If-None-Match": f.object.httpEtag },
        }),
        env,
        f.ctx,
      )
      expect(notModified.status).toBe(304)
      expect(notModified.headers.get("Content-Encoding")).toBe("br")
      expect(notModified.headers.get("ETag")).toBe(f.object.httpEtag)
      expect(notModified.body).toBeNull()
    }
    expect(edgeCache.match).not.toHaveBeenCalled()
    expect(edgeCache.put).not.toHaveBeenCalled()
  })

  it.each([
    "/prices-private",
    "/Prices-private/v1/index.json",
    "/prices-private/",
    "/prices-private%2fv1/index.json",
    "/prices-private\\v1/index.json",
    "/%70rices-private/v1/index.json",
    "//prices-private/v1/index.json",
    "/prices-private/v1/%69ndex.json",
    "/prices-private/v1//index.json",
    "/prices-private/v1/../v1/index.json",
    "/prices-private/v1/latest/BP01." + HASH + ".json",
    "/prices-private/v1/latest/bp01." + HASH.toUpperCase() + ".json",
    "/prices-private/v1/history/bp01/2026-13." + HASH + ".json",
    "/prices-private/v1/history/bp01/1999-01." + HASH + ".json",
    "/prices-private/v1/buy/latest/bp01." + HASH + ".json",
    "/prices-private/v1/summary." + HASH + ".json",
    "/prices-private/v2/index.json",
  ])("closes malformed or unknown keys before the bucket and assets (%s)", async (path) => {
    const f = fixture()
    const response = await worker.fetch(
      request(path),
      { ...f.env, PRICE_PRIVATE_BUCKET: { get: f.get, head: f.head } },
      f.ctx,
    )
    expect(response.status).toBe(404)
    expect(response.headers.get("Cache-Control")).toBe("no-store")
    expect(f.get).not.toHaveBeenCalled()
    expect(f.head).not.toHaveBeenCalled()
    expect(f.assets).not.toHaveBeenCalled()
  })

  it("rejects unsupported methods, a missing binding or object, and prod or alias access", async () => {
    const f = fixture()
    const key = "/prices-private/v1/index.json"
    const env = { ...f.env, PRICE_PRIVATE_BUCKET: { get: f.get, head: f.head } }
    const unsupported = await worker.fetch(request(key, { method: "POST" }), env, f.ctx)
    expect(unsupported.status).toBe(405)
    expect(unsupported.headers.get("Allow")).toBe("GET, HEAD")
    expect(unsupported.headers.get("Cache-Control")).toBe("no-store")
    const missingBinding = await worker.fetch(request(key), f.env, f.ctx)
    expect(missingBinding.status).toBe(404)
    const prod = await worker.fetch(request(key), { ...env, SVE_SITE_DEPLOY: "prod" }, f.ctx)
    expect(prod.status).toBe(404)
    const alias = await worker.fetch(new Request("https://alias.example" + key), env, f.ctx)
    expect(alias.status).toBe(404)
    expect(f.get).not.toHaveBeenCalled()
    f.get.mockResolvedValueOnce(null)
    const missingKey = await worker.fetch(request(key), env, f.ctx)
    expect(missingKey.status).toBe(404)
    expect(missingKey.headers.get("Cache-Control")).toBe("no-store")
    expect(f.assets).not.toHaveBeenCalled()
  })
})
