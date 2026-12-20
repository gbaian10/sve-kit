import type {
  Breadcrumb,
  DataCollection,
  ErrorEvent,
  EventHint,
  Integration,
  StackFrame,
  StreamedSpanJSON,
} from "@sentry/core"

import { ADMIN_REPORTS_API, ADMIN_REPORTS_PAGE, CARD_REPORT_PATH } from "../domain/card-report"
import { DECKLOG_ORIGINS, DECKLOG_PATH } from "../domain/decklog"

export const sentryDataCollection: DataCollection = {
  userInfo: false,
  cookies: false,
  httpHeaders: false,
  httpBodies: [],
  urlQueryParams: false,
  databaseQueryData: false,
  stackFrameVariables: false,
  frameContextLines: 0,
}

const routeGroups = new Set([
  "/",
  "/account",
  "/api/account",
  "/api/account/decks",
  "/api/auth",
  "/api/auth/:provider/callback",
  CARD_REPORT_PATH,
  ADMIN_REPORTS_PAGE,
  ADMIN_REPORTS_API,
  "/api/deck-shares",
  DECKLOG_PATH,
  "/assets",
  "/cards",
  "/cards/:cardNo/:slug?",
  "/cards/_provisional/:intId",
  "/cards/scan",
  "/cdn",
  "/cdn-preview",
  "/decks",
  "/decks/:deckId",
  "/decks/import",
  "/play",
  "/rules",
  "/rules/errata",
  "/sets",
  "/settings",
])

function routeGroup(path: string): string {
  if (/^\/api\/auth\/[^/]+\/callback$/.test(path)) return "/api/auth/:provider/callback"
  let group = path.replace(/\/$/, "") || "/"
  while (group !== "") {
    if (routeGroups.has(group)) return group
    group = group.slice(0, group.lastIndexOf("/"))
  }
  return "/*"
}

function httpUrl(value: string, base?: string): URL | undefined {
  try {
    const url = new URL(value, base)
    return url.protocol === "https:" || url.protocol === "http:" ? url : undefined
  } catch {
    return undefined
  }
}

const relativeUrlOrigin = "https://invalid.invalid"

function siteRoute(value: string): string {
  const url = httpUrl(value, relativeUrlOrigin)
  return url === undefined ? "/*" : routeGroup(url.pathname)
}

// Keep debug IDs and executable locations so Sentry can still resolve the source maps.
function scriptLocation(value: string | undefined): string | undefined {
  if (!value) return undefined
  const [file = ""] = value.split(/[?#]/, 1)
  if (file === "/worker.js" || /^(?:\.\/)?[\w.-]+\.m?js$/.test(file)) return file
  const url = httpUrl(file)
  if (url && /^\/assets\/[\w.-]+\.m?js$/.test(url.pathname)) return url.origin + url.pathname
  return undefined
}

function scrubFrame(frame: StackFrame): StackFrame {
  const filename = scriptLocation(frame.filename)
  const absolute = scriptLocation(frame.abs_path)
  return {
    ...(filename === undefined ? {} : { filename }),
    ...(absolute === undefined ? {} : { abs_path: absolute }),
    ...(frame.lineno === undefined ? {} : { lineno: frame.lineno }),
    ...(frame.colno === undefined ? {} : { colno: frame.colno }),
    ...(frame.in_app === undefined ? {} : { in_app: frame.in_app }),
  }
}

const privateRoutes = new Set([
  "/api/account",
  "/api/account/decks",
  "/api/auth",
  "/api/auth/:provider/callback",
  "/api/deck-shares",
  DECKLOG_PATH,
  "/decks",
])

function scrubPersonalText(text: string): string {
  return text
    .replaceAll(
      /[\p{L}\p{N}\p{M}_.!#$%&'*+/=?^`{|}~-]+(?:@|%40)[\p{L}\p{N}\p{M}_-]+(?:\.[\p{L}\p{N}\p{M}_-]+)*/gu,
      "[redacted]",
    )
    .replaceAll(/\beyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b/g, "[redacted]")
    .replaceAll(/[A-Za-z0-9_-]{20,}/g, "[redacted]")
}

function scrubUrl(value: string, { pathOnly = false } = {}): string | undefined {
  const url = httpUrl(value, relativeUrlOrigin)
  if (url === undefined) return undefined
  let path: string
  try {
    path = decodeURIComponent(url.pathname).split(/[?#]/, 1)[0] ?? "/"
  } catch {
    return undefined
  }
  if (url.origin === DECKLOG_ORIGINS.jp || url.origin === DECKLOG_ORIGINS.en)
    path = path.replace(/^(\/(?:system\/app\/api\/view|view|copy))\/.*$/, "$1")
  // Browser routes match regardless of case.
  const group = routeGroup(pathOnly ? path.toLowerCase() : path)
  const pathname = privateRoutes.has(group) ? group : path
  const origin = pathOnly || url.origin === relativeUrlOrigin ? "" : url.origin
  return scrubPersonalText(origin) + pathname.split("/").map(scrubPersonalText).join("/")
}

function scrubDiagnostic(input: string): string {
  let text = input
  if (text.length > 4096) {
    // Keep enough lookahead to redact tokens across the output boundary.
    text = text.slice(0, 4096).replace(/[\s"<>][^\s"<>]*$|^[^\s"<>]+$/, "")
  }
  const payload = text.search(/["'](?:contact|description|body)["']\s*:|\bcontact\s*[:=]/i)
  if (payload !== -1) {
    const objectStart = text.lastIndexOf("{", payload)
    text = `${text.slice(0, objectStart === -1 ? payload : objectStart)}[redacted]`
  }
  return scrubPersonalText(
    text
      .replaceAll(
        /\b(?:cookie|authorization|cf-access-[\w-]+|(?:request|response|report) (?:body|payload))["']?\s*[:=][^\r\n]*/gi,
        "[redacted]",
      )
      .replaceAll(
        /(?:\b(?:https?|wss?):\/\/|(?:\.\.?\/|\/))[^\s"<>]*|(?<![\w.%-])[\w.%-]+[?#][^\s"<>]*/gi,
        (url) => scrubUrl(url) ?? "[redacted]",
      )
      .replaceAll(/\B\?[^\s"<>]*=[^\s"<>]*/g, "[redacted]")
      .replaceAll(/\bBearer\s+[A-Za-z0-9_.~+/=-]+/gi, "[redacted]")
      .replaceAll(
        /(?:\b(?:code|state)\s*=|["'](?:code|state)["']\s*:|\b(?:oauth (?:code|state)|user[_. -]?id|account[_. -]?id)["']?\s*[:=])\s*(?:"[^"]*"|'[^']*'|[^\s,;}&]+)/gi,
        "[redacted]",
      ),
  ).slice(0, 250)
}

function scrubErrorType(type: string): string {
  // A custom name is useful for grouping; arbitrary text in Error.name is not a type.
  const name = /^[\p{ID_Start}$_][\p{ID_Continue}$]*$/u.test(type)
  return name && !/^[a-f0-9]{20,}$/i.test(type) ? type : "Error"
}

function httpMethod(value: unknown): string | undefined {
  return typeof value === "string" && /^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$/.test(value)
    ? value
    : undefined
}

export function scrubSentryBreadcrumb(breadcrumb: Breadcrumb): Breadcrumb | null {
  const { category, timestamp, level, data } = breadcrumb
  const metadata = {
    ...(typeof timestamp === "number" ? { timestamp } : {}),
    ...(level === undefined ? {} : { level }),
  }
  switch (category) {
    case "navigation": {
      const from = typeof data?.["from"] === "string" ? scrubUrl(data["from"]) : undefined
      const to = typeof data?.["to"] === "string" ? scrubUrl(data["to"]) : undefined
      return {
        ...metadata,
        category,
        data: {
          ...(from === undefined ? {} : { from }),
          ...(to === undefined ? {} : { to }),
        },
      }
    }
    case "ui.click": {
      // The SDK selector can include IDs, classes and attributes populated from user input.
      const target = breadcrumb.message?.split(" > ").at(-1) ?? ""
      const tag = /^(button|a|input|select|textarea|label)(?=[.#[\s]|$)/.exec(target)?.[0]
      return { ...metadata, category, message: tag ?? "click" }
    }
    case "xhr":
    case "fetch": {
      const url = typeof data?.["url"] === "string" ? scrubUrl(data["url"]) : undefined
      const method = httpMethod(data?.["method"])
      const status: unknown = data?.["status_code"]
      return {
        ...metadata,
        category,
        type: "http",
        data: {
          ...(url === undefined ? {} : { url }),
          ...(method === undefined ? {} : { method }),
          ...(typeof status === "number" ? { status_code: status } : {}),
        },
      }
    }
    default:
      return null
  }
}

export function scrubSentryError(event: ErrorEvent, hint: EventHint): ErrorEvent {
  hint.attachments = []
  const { event_id, timestamp, level, platform, release, environment, exception, debug_meta } =
    event
  const trace = event.contexts?.trace
  const requestUrl = event.request?.url
  const route = requestUrl ? siteRoute(requestUrl) : undefined
  const requestPath = requestUrl ? (scrubUrl(requestUrl, { pathOnly: true }) ?? "/*") : undefined
  // Report text is free-form and can be echoed by an exception without matching a secret pattern.
  const allowDiagnosticText =
    route !== CARD_REPORT_PATH &&
    route !== ADMIN_REPORTS_API &&
    route !== ADMIN_REPORTS_PAGE &&
    event.request?.data === undefined
  const breadcrumbs = event.breadcrumbs?.flatMap(
    (breadcrumb) => scrubSentryBreadcrumb(breadcrumb) ?? [],
  )
  const message =
    allowDiagnosticText && event.message !== undefined ? scrubDiagnostic(event.message) : undefined
  const values = exception?.values?.map(({ type, value, mechanism, stacktrace }) => ({
    type: type === undefined ? "Error" : scrubErrorType(type),
    ...(allowDiagnosticText && value !== undefined ? { value: scrubDiagnostic(value) } : {}),
    ...(mechanism?.handled === undefined
      ? {}
      : { mechanism: { type: "generic", handled: mechanism.handled } }),
    ...(stacktrace?.frames ? { stacktrace: { frames: stacktrace.frames.map(scrubFrame) } } : {}),
  }))
  const images = debug_meta?.images?.flatMap((entry) => {
    const file = scriptLocation(entry.code_file)
    return entry.type === "sourcemap" && file !== undefined
      ? [{ type: entry.type, code_file: file, debug_id: entry.debug_id }]
      : []
  })
  return {
    type: undefined,
    ...(event_id === undefined ? {} : { event_id }),
    ...(timestamp === undefined ? {} : { timestamp }),
    ...(level === undefined ? {} : { level }),
    ...(platform === undefined ? {} : { platform }),
    ...(release === undefined ? {} : { release }),
    ...(environment === undefined ? {} : { environment }),
    ...(requestPath === undefined ? {} : { request: { url: requestPath } }),
    ...(message === undefined ? {} : { message }),
    ...(breadcrumbs?.length ? { breadcrumbs } : {}),
    ...(trace ? { contexts: { trace: { trace_id: trace.trace_id, span_id: trace.span_id } } } : {}),
    ...(images?.length ? { debug_meta: { images } } : {}),
    ...(values?.length
      ? { exception: { values } }
      : message === undefined
        ? { exception: { values: [{ type: "Error" }] } }
        : {}),
  }
}

const traceKeys = new Set(["trace_id", "public_key", "sampled", "sample_rate", "sample_rand"])

const spanAttributes = new Set([
  "sentry.op",
  "sentry.origin",
  "sentry.kind",
  "sentry.segment.id",
  "sentry.segment.name.source",
  "sentry.sdk.name",
  "sentry.sdk.version",
  "sentry.release",
  "sentry.environment",
  "sentry.trace.lifecycle",
  "sentry.sample_rate",
  "http.response.status_code",
])

function spanName(span: StreamedSpanJSON, browserOrigin?: string): string {
  const attributes = span.attributes
  const operation = attributes["sentry.op"]
  if (operation === "http.server" || operation === "http.client") {
    // Streamed HTTP spans carry the route and method separately from their display name.
    const method = httpMethod(attributes["http.request.method"])
    const path = attributes["url.path"]
    const full = attributes["url.full"]
    const url = typeof full === "string" ? httpUrl(full, browserOrigin) : undefined
    const route =
      operation === "http.client" && (url === undefined || url.origin !== browserOrigin)
        ? "external"
        : siteRoute(typeof path === "string" ? path : (url?.pathname ?? "/*"))
    return method === undefined ? route : `${method} ${route}`
  }
  if (span.is_segment) {
    if (attributes["sentry.segment.name.source"] === "route" && routeGroups.has(span.name))
      return span.name
    return siteRoute(span.name)
  }
  return typeof operation === "string" ? operation : "span"
}

export function scrubSentrySpan(span: StreamedSpanJSON, browserOrigin?: string): StreamedSpanJSON {
  const { trace_id, parent_span_id, span_id, start_timestamp, end_timestamp, status, is_segment } =
    span
  const safeSpan = {
    trace_id,
    ...(parent_span_id === undefined ? {} : { parent_span_id }),
    span_id,
    start_timestamp,
    ...(end_timestamp === undefined ? {} : { end_timestamp }),
    status,
    is_segment,
  }
  try {
    const attributes = Object.fromEntries(
      Object.entries(span.attributes).filter(
        ([key, value]) =>
          spanAttributes.has(key) ||
          (typeof value === "number" &&
            /^browser\.web_vital\.(ttfb|fp|fcp|lcp|cls|inp|fid)\.value$/.test(key)),
      ),
    )
    // The SDK may refresh the segment name after this callback. Omit its original name attribute.
    return { ...safeSpan, name: spanName(span, browserOrigin), attributes }
  } catch {
    // An exception from beforeSendSpan makes the SDK send the original span.
    return { ...safeSpan, name: "span", attributes: {} }
  }
}

export const sentryPrivacyIntegration: Integration = {
  name: "SveTelemetryPrivacy",
  setup(client) {
    client.on("beforeEnvelope", ([headers]) => {
      // Incoming baggage and SDK-computed transaction names are separate from the event/span body.
      const trace = headers.trace
      if (trace && typeof trace === "object") {
        headers.trace = Object.fromEntries(
          Object.entries(trace).filter(([key]) => traceKeys.has(key)),
        )
      }
    })
  },
}
