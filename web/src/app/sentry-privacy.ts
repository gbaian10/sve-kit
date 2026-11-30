import type {
  DataCollection,
  ErrorEvent,
  EventHint,
  Integration,
  StackFrame,
  StreamedSpanJSON,
} from "@sentry/core"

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
  "/api/card-reports",
  "/api/deck-shares",
  "/api/decklog",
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
  "/errata",
  "/play",
  "/rules",
  "/rules/errata",
  "/sets",
  "/sets/:code",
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

function siteRoute(value: string): string {
  const url = httpUrl(value, "https://invalid.invalid/")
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

const errorTypes = new Set([
  "Error",
  "TypeError",
  "ReferenceError",
  "SyntaxError",
  "RangeError",
  "URIError",
  "AggregateError",
  "DOMException",
])

export function scrubSentryError(event: ErrorEvent, hint: EventHint): ErrorEvent {
  // Exception messages and context can contain submitted data even when there is no request body.
  hint.attachments = []
  const { event_id, timestamp, level, platform, release, environment, exception, debug_meta } =
    event
  const trace = event.contexts?.trace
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
    ...(event.request?.url ? { request: { url: siteRoute(event.request.url) } } : {}),
    ...(trace ? { contexts: { trace: { trace_id: trace.trace_id, span_id: trace.span_id } } } : {}),
    ...(images?.length ? { debug_meta: { images } } : {}),
    exception: exception?.values?.length
      ? {
          values: exception.values.map(({ type, mechanism, stacktrace }) => ({
            type: type !== undefined && errorTypes.has(type) ? type : "Error",
            ...(mechanism?.handled === undefined
              ? {}
              : {
                  mechanism: { type: "generic", handled: mechanism.handled },
                }),
            ...(stacktrace?.frames
              ? { stacktrace: { frames: stacktrace.frames.map(scrubFrame) } }
              : {}),
          })),
        }
      : { values: [{ type: "Error" }] },
  }
}

const spanAttributes = [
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
]

function spanName(span: StreamedSpanJSON, browserOrigin?: string): string {
  const attributes = span.attributes
  const operation = attributes["sentry.op"]
  if (operation === "http.server" || operation === "http.client") {
    // Streamed HTTP spans carry the route and method separately from their display name.
    const method = attributes["http.request.method"]
    const path = attributes["url.path"]
    const full = attributes["url.full"]
    const url = typeof full === "string" ? httpUrl(full, browserOrigin) : undefined
    const route =
      operation === "http.client" && (url === undefined || url.origin !== browserOrigin)
        ? "external"
        : siteRoute(typeof path === "string" ? path : (url?.pathname ?? "/*"))
    return typeof method === "string" && /^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$/.test(method)
      ? `${method} ${route}`
      : route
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
          spanAttributes.includes(key) ||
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
        const keys = ["trace_id", "public_key", "sampled", "sample_rate", "sample_rand"]
        headers.trace = Object.fromEntries(
          Object.entries(trace).filter(([key]) => keys.includes(key)),
        )
      }
    })
  },
}
