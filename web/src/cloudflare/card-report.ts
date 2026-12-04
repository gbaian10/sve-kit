import {
  CARD_REPORT_REPOSITORY,
  CARD_REPORT_TYPES,
  type CardReportInput,
  REPORT_CONTACT_LIMIT,
  REPORT_DAILY_LIMIT_ERROR,
  REPORT_DESCRIPTION_LIMIT,
  REPORT_TURNSTILE_ACTION,
} from "../domain/card-report"
import { officialCardUrl } from "../domain/cardRoute"
import { isUiLanguage } from "../i18n/languages"
import { readJsonBody } from "./body"

interface Limiter {
  limit(input: { key: string }): Promise<{ success: boolean }>
}

export interface CardReportEnv {
  readonly TURNSTILE_SECRET?: string
  readonly REPORT_GITHUB_APP_ID?: string
  readonly REPORT_GITHUB_INSTALLATION_ID?: string
  readonly REPORT_GITHUB_PRIVATE_KEY?: string
  readonly CARD_REPORT_VERIFY_LIMITER?: Limiter
  readonly CARD_REPORT_LIMITER?: Limiter
  readonly CARD_REPORT_KV?: {
    get(key: string): Promise<string | null>
    put(key: string, value: string, options: { expirationTtl: number }): Promise<void>
  }
}

const SITEVERIFY = "https://challenges.cloudflare.com/turnstile/v0/siteverify"
const TEST_TURNSTILE_SECRET = "1x0000000000000000000000000000000AA"
const GITHUB = "https://api.github.com"
const GITHUB_HEADERS = {
  Accept: "application/vnd.github+json",
  "User-Agent": "sve-kit-card-report",
  "X-GitHub-Api-Version": "2022-11-28",
}
const MAX_BODY_BYTES = 32 * 1024
const DAILY_LIMIT = 100
const DAY_SECONDS = 24 * 60 * 60
const CARD_NO = /^[A-Z0-9][A-Za-z0-9]*-(?:[A-ZⓈ]*[0-9]+[A-Za-z0-9Ⓢ]*|S?EP)$/u
const DATA_VERSION = /^(?:preview-)?[0-9]{8}T[0-9]{6}Z-[0-9]{4}$/u
// eslint-disable-next-line no-control-regex -- Reports permit tabs and line breaks within otherwise visible text.
const DISALLOWED_TEXT = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\p{Bidi_Control}]/u
const encoder = new TextEncoder()

type FailureStage =
  | "request"
  | "fields"
  | "configuration"
  | "verify-rate-limit"
  | "siteverify"
  | "rate-limit"
  | "daily-limit"
  | "github-jwt"
  | "github-installation"
  | "github-issue"

function json(body: Record<string, string | number>, status: number): Response {
  return Response.json(body, {
    status,
    headers: {
      "Cache-Control": "no-store",
      ...(status === 405 ? { Allow: "POST" } : {}),
    },
  })
}

function failure(stage: FailureStage, error: string, status: number): Response {
  console.error(`card-report: ${stage}`)
  return json({ error }, status)
}

async function readReport(request: Request): Promise<CardReportInput | null> {
  try {
    const value = await readJsonBody(request.body, MAX_BODY_BYTES)
    if (typeof value !== "object" || value === null || Array.isArray(value)) return null
    const {
      cardNo,
      printingIntId,
      edition,
      uiLanguage,
      dataVersion,
      type,
      description,
      contact = "",
      token,
    } = value as Record<string, unknown>
    const reportType = CARD_REPORT_TYPES.find((candidate) => candidate === type)
    if (
      (cardNo !== null &&
        (typeof cardNo !== "string" || cardNo.length > 32 || !CARD_NO.test(cardNo))) ||
      (cardNo === null
        ? typeof printingIntId !== "number" ||
          !Number.isInteger(printingIntId) ||
          printingIntId <= 0 ||
          printingIntId > 0xffffffff
        : printingIntId !== null) ||
      (edition !== "jp" && edition !== "en") ||
      !isUiLanguage(uiLanguage) ||
      typeof dataVersion !== "string" ||
      !DATA_VERSION.test(dataVersion) ||
      !reportType ||
      typeof description !== "string" ||
      description.length > REPORT_DESCRIPTION_LIMIT ||
      !description.trim() ||
      DISALLOWED_TEXT.test(description) ||
      typeof contact !== "string" ||
      contact.length > REPORT_CONTACT_LIMIT ||
      DISALLOWED_TEXT.test(contact) ||
      /[\r\n\t]/u.test(contact) ||
      typeof token !== "string" ||
      token.length > 2048 ||
      !token.trim() ||
      DISALLOWED_TEXT.test(token)
    )
      return null
    return {
      cardNo,
      printingIntId: typeof printingIntId === "number" ? printingIntId : null,
      edition,
      uiLanguage,
      dataVersion,
      type: reportType,
      description: description.trim(),
      contact: contact.trim(),
      token,
    }
  } catch {
    return null
  }
}

async function post(
  url: string,
  body: Record<string, unknown>,
  headers?: Record<string, string>,
): Promise<unknown> {
  // eslint-disable-next-line no-restricted-globals -- Upstream credentials are only available in the Worker.
  const response = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...headers },
    body: JSON.stringify(body),
    // Workers reject redirect: "error"; with "manual" a 3xx is not ok and fails below.
    redirect: "manual",
    signal: AbortSignal.timeout(10_000),
  })
  if (!response.ok) throw new Error("Upstream request failed")
  return response.json()
}

function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null
    ? (value as Record<string, unknown>)[name]
    : undefined
}

function base64Url(binary: string): string {
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/u, "")
}

async function signAppJwt(appId: string, privateKey: string): Promise<string> {
  const algorithm = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }
  const pem = privateKey.replace(/-----BEGIN PRIVATE KEY-----|-----END PRIVATE KEY-----|\s/gu, "")
  const key = await crypto.subtle.importKey(
    "pkcs8",
    Uint8Array.from(atob(pem), (char) => char.charCodeAt(0)),
    algorithm,
    false,
    ["sign"],
  )
  const now = Math.floor(Date.now() / 1000)
  const unsigned = [
    base64Url(JSON.stringify({ alg: "RS256", typ: "JWT" })),
    base64Url(JSON.stringify({ iat: now - 60, exp: now + 300, iss: appId })),
  ].join(".")
  const signature = await crypto.subtle.sign(algorithm, key, encoder.encode(unsigned))
  return `${unsigned}.${base64Url(String.fromCharCode(...new Uint8Array(signature)))}`
}

async function sourceKey(request: Request, secret: string): Promise<string> {
  const ip = request.headers.get("CF-Connecting-IP") ?? ""
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  )
  const signed = await crypto.subtle.sign("HMAC", key, encoder.encode(`card-report:${ip}`))
  return base64Url(String.fromCharCode(...new Uint8Array(signed)))
}

function plainTextMarkdown(text: string): string {
  // Indent every physical line so user Markdown cannot escape the literal block.
  return text
    .replace(/(?<![\p{L}\p{N}._%+-])@/gu, "@\u200b")
    .split(/\r\n|[\r\n]/u)
    .map((line) => `    ${line}`)
    .join("\n")
}

async function exchangeInstallationToken(jwt: string, installationId: string): Promise<string> {
  const installation = await post(
    `${GITHUB}/app/installations/${installationId}/access_tokens`,
    { repositories: [CARD_REPORT_REPOSITORY.split("/")[1]], permissions: { issues: "write" } },
    { ...GITHUB_HEADERS, Authorization: `Bearer ${jwt}` },
  )
  const accessToken = field(installation, "token")
  if (typeof accessToken !== "string" || !accessToken) throw new Error("Missing installation token")
  return accessToken
}

async function createIssue(report: CardReportInput, accessToken: string): Promise<number> {
  const card = report.cardNo ?? `Printing ${String(report.printingIntId)}`
  const body = [
    `- Card number: ${report.cardNo ?? "—"}`,
    ...(report.printingIntId === null ? [] : [`- Printing ID: ${String(report.printingIntId)}`]),
    `- Edition: ${report.edition.toUpperCase()}`,
    `- Interface language: ${report.uiLanguage}`,
    `- Data version: ${report.dataVersion}`,
    `- Issue type: ${report.type}`,
    `- 聯絡方式：${report.contact ? "已提供（不公開）" : "未提供"}`,
    ...(report.cardNo === null
      ? []
      : [`- Official card page: ${officialCardUrl(report.edition, report.cardNo)}`]),
    "",
    "### Description",
    "",
    plainTextMarkdown(report.description),
  ].join("\n")
  const result = await post(
    `${GITHUB}/repos/${CARD_REPORT_REPOSITORY}/issues`,
    {
      title: `[${report.edition.toUpperCase()}] ${card} · ${report.type}`,
      body,
      labels: ["card-report"],
    },
    { ...GITHUB_HEADERS, Authorization: `Bearer ${accessToken}` },
  )
  const number = field(result, "number")
  if (typeof number !== "number" || !Number.isSafeInteger(number) || number <= 0)
    throw new Error("Missing issue number")
  return number
}

export async function submitCardReport(request: Request, env: CardReportEnv): Promise<Response> {
  if (request.method !== "POST") return failure("request", "method-not-allowed", 405)
  const url = new URL(request.url)
  const origin = request.headers.get("Origin")
  if (origin !== null && origin !== url.origin) return failure("request", "invalid-report", 403)
  if (
    request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase() !== "application/json"
  )
    return failure("request", "invalid-report", 415)
  const report = await readReport(request)
  if (!report) return failure("fields", "invalid-report", 400)

  const secret = env.TURNSTILE_SECRET
  const appId = env.REPORT_GITHUB_APP_ID
  const installationId = env.REPORT_GITHUB_INSTALLATION_ID
  const privateKey = env.REPORT_GITHUB_PRIVATE_KEY
  const verifyLimiter = env.CARD_REPORT_VERIFY_LIMITER
  const limiter = env.CARD_REPORT_LIMITER
  const kv = env.CARD_REPORT_KV
  const testSecret = secret === TEST_TURNSTILE_SECRET
  if (
    !secret?.trim() ||
    !appId ||
    !/^[0-9]+$/u.test(appId) ||
    !installationId ||
    !/^[0-9]+$/u.test(installationId) ||
    !privateKey?.trim() ||
    !verifyLimiter ||
    !limiter ||
    !kv ||
    (testSecret && url.hostname !== "dev.svekit.app")
  )
    return failure("configuration", "not-configured", 503)

  let stage: FailureStage = "verify-rate-limit"
  try {
    const key = await sourceKey(request, secret)
    if (!(await verifyLimiter.limit({ key })).success) return failure(stage, "rate-limited", 429)
    stage = "siteverify"
    const verification = await post(SITEVERIFY, { secret, response: report.token })
    const errors = field(verification, "error-codes")
    if (Array.isArray(errors)) {
      if (errors.includes("missing-input-secret") || errors.includes("invalid-input-secret"))
        return failure(stage, "not-configured", 503)
      if (errors.includes("internal-error")) return failure(stage, "server-error", 502)
    }
    if (
      field(verification, "success") !== true ||
      (!testSecret &&
        (field(verification, "hostname") !== url.hostname ||
          field(verification, "action") !== REPORT_TURNSTILE_ACTION))
    )
      return failure(stage, "verification-failed", 403)
    stage = "rate-limit"
    const limit = await limiter.limit({ key })
    if (!limit.success) return failure(stage, "rate-limited", 429)
    stage = "daily-limit"
    const dayKey = `daily:${new Date().toISOString().slice(0, 10)}`
    const count = Number((await kv.get(dayKey)) ?? "0")
    if (!Number.isSafeInteger(count) || count < 0) throw new Error("Invalid daily report count")
    if (count >= DAILY_LIMIT) return failure(stage, REPORT_DAILY_LIMIT_ERROR, 429)
    stage = "github-jwt"
    const jwt = await signAppJwt(appId, privateKey)
    stage = "github-installation"
    const accessToken = await exchangeInstallationToken(jwt, installationId)
    stage = "github-issue"
    const issueNumber = await createIssue(report, accessToken)
    await Promise.all([
      kv.put(dayKey, String(count + 1), { expirationTtl: 2 * DAY_SECONDS }).catch(() => {
        console.error("card-report: daily-count-store")
      }),
      report.contact
        ? kv
            .put(
              String(issueNumber),
              JSON.stringify({ contact: report.contact, createdAt: new Date().toISOString() }),
              { expirationTtl: 60 * DAY_SECONDS },
            )
            .catch(() => {
              console.error("card-report: contact-store")
            })
        : undefined,
    ])
    return json({ issueNumber }, 201)
  } catch {
    return failure(stage, "server-error", 502)
  }
}
