import {
  CARD_REPORT_TYPES,
  type CardReportInput,
  REPORT_CONTACT_LIMIT,
  REPORT_DAILY_LIMIT_ERROR,
  REPORT_DESCRIPTION_LIMIT,
  REPORT_TURNSTILE_ACTION,
} from "../domain/card-report"
import { isUiLanguage } from "../i18n/languages"
import { readJsonBody } from "./body"
import { d1Database } from "./db"
import { insertCardReport } from "./report-db"
import { field, post, postJson } from "./report-http"

interface Limiter {
  limit(input: { key: string }): Promise<{ success: boolean }>
}

export interface CardReportEnv {
  readonly TURNSTILE_SECRET?: string
  readonly REPORT_NOTIFY_WEBHOOK?: string
  readonly CARD_REPORT_VERIFY_LIMITER?: Limiter
  readonly CARD_REPORT_LIMITER?: Limiter
}

const SITEVERIFY = "https://challenges.cloudflare.com/turnstile/v0/siteverify"
const TEST_TURNSTILE_SECRET = "1x0000000000000000000000000000000AA"
const MAX_BODY_BYTES = 32 * 1024
const CARD_NO = /^[A-Z0-9][A-Za-z0-9]*-(?:[A-ZⓈ]*[0-9]+[A-Za-z0-9Ⓢ]*|S?EP)$/u
const DATA_VERSION = /^(?:preview-)?[0-9]{8}T[0-9]{6}Z-[0-9]{4}$/u
// eslint-disable-next-line no-control-regex -- Reports permit tabs and line breaks within otherwise visible text.
export const DISALLOWED_REPORT_TEXT = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\p{Bidi_Control}]/u
const encoder = new TextEncoder()

type FailureStage =
  | "request"
  | "fields"
  | "configuration"
  | "verify-rate-limit"
  | "siteverify"
  | "rate-limit"
  | "daily-limit"
  | "store"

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
      DISALLOWED_REPORT_TEXT.test(description) ||
      typeof contact !== "string" ||
      contact.length > REPORT_CONTACT_LIMIT ||
      DISALLOWED_REPORT_TEXT.test(contact) ||
      /[\r\n\t]/u.test(contact) ||
      typeof token !== "string" ||
      token.length > 2048 ||
      !token.trim() ||
      DISALLOWED_REPORT_TEXT.test(token)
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

function base64Url(binary: string): string {
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/u, "")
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

async function notifyReport(webhook: string, report: CardReportInput): Promise<void> {
  try {
    const url = new URL(webhook)
    if (url.origin !== "https://discord.com" || !url.pathname.startsWith("/api/webhooks/"))
      throw new Error("Invalid Discord webhook")
    const card = report.cardNo ?? `印刷 #${String(report.printingIntId)}`
    const response = await postJson(url.href, {
      content: `有新回報：${card} · ${report.type}`,
      allowed_mentions: { parse: [] },
    })
    if (!response.ok) throw new Error("Discord notification failed")
  } catch {
    console.error("card-report: notify")
  }
}

export async function submitCardReport(
  request: Request,
  env: CardReportEnv,
  binding: unknown,
  waitUntil: (promise: Promise<unknown>) => void,
): Promise<Response> {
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
  const verifyLimiter = env.CARD_REPORT_VERIFY_LIMITER
  const limiter = env.CARD_REPORT_LIMITER
  const db = d1Database(binding)
  const testSecret = secret === TEST_TURNSTILE_SECRET
  if (
    !secret?.trim() ||
    !verifyLimiter ||
    !limiter ||
    db === null ||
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
    stage = "store"
    if (!(await insertCardReport(db, report, key, Date.now())))
      return failure("daily-limit", REPORT_DAILY_LIMIT_ERROR, 429)
    const webhook = env.REPORT_NOTIFY_WEBHOOK?.trim()
    if (webhook) waitUntil(notifyReport(webhook, report))
    return json({ status: "pending" }, 201)
  } catch {
    return failure(stage, "server-error", 502)
  }
}
