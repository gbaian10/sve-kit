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
  "/cards/scan",
  "/cdn",
  "/cdn-preview",
  "/decks",
  "/decks/import",
  "/errata",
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

function routeName(value: string): string {
  const [method = "", target] = value.split(/ (?=\/|https?:\/\/)/, 2)
  const url = URL.parse(target ?? value, "https://invalid.invalid/")
  const route = url && /^(https?):$/.test(url.protocol) ? routeGroup(url.pathname) : "/*"
  return target !== undefined && /^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$/.test(method)
    ? `${method} ${route}`
    : route
}

// Keep debug IDs and executable locations so Sentry can still resolve the source maps.
function scriptLocation(value: string | undefined): string | undefined {
  if (!value) return undefined
  const [file = ""] = value.split(/[?#]/, 1)
  if (/^(?:\.\/)?[\w.-]+\.m?js$/.test(file)) return file
  const url = URL.parse(file)
  if (url && /^https?:$/.test(url.protocol) && /^\/assets\/[\w.-]+\.m?js$/.test(url.pathname))
    return url.origin + url.pathname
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
    ...(event.request?.url ? { request: { url: routeName(event.request.url) } } : {}),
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
  "sentry.measurement_unit",
  "sentry.measurement_value",
]

export function scrubSentrySpan(span: StreamedSpanJSON): StreamedSpanJSON {
  const {
    trace_id,
    parent_span_id,
    span_id,
    name,
    start_timestamp,
    end_timestamp,
    status,
    is_segment,
  } = span
  const op = span.attributes["sentry.op"]
  const hasRoute = is_segment || op === "http.client"
  const attributes = Object.fromEntries(
    spanAttributes.flatMap((key) => {
      const value = span.attributes[key]
      return value === undefined ? [] : [[key, value]]
    }),
  )
  // The SDK may refresh the segment name after this callback. Omit its original name attribute.
  return {
    trace_id,
    ...(parent_span_id === undefined ? {} : { parent_span_id }),
    span_id,
    start_timestamp,
    ...(end_timestamp === undefined ? {} : { end_timestamp }),
    status,
    is_segment,
    name: hasRoute ? routeName(name) : typeof op === "string" ? op : "span",
    attributes,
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
