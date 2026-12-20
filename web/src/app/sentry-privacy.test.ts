import { createEnvelope, type Envelope, type ErrorEvent, type EventHint } from "@sentry/core"
import { BrowserClient, defaultStackParser } from "@sentry/react"
import { describe, expect, it } from "vitest"

import { sentrySampleRate } from "./sentry-config"
import {
  scrubSentryBreadcrumb,
  scrubSentryError,
  scrubSentrySpan,
  sentryPrivacyIntegration,
} from "./sentry-privacy"

const callback =
  "https://example.test/api/auth/discord/callback?code=single-use-code&state=private-state#private-fragment"
const report = { contact: "reporter@example.test", description: "private report contents" }
const headers = {
  Cookie: "secret-session-cookie",
  Authorization: "Bearer secret-access-token",
  "Cf-Access-Jwt-Assertion": "secret-access-jwt",
  "CF-Access-Client-Id": "secret-access-id",
  "cf-access-client-secret": "secret-access-client-secret",
}
const spanContext = { trace_id: "trace", span_id: "span" }
const account = "user-account-id"
const secrets = [
  "single-use-code",
  "private-state",
  "private-fragment",
  "private-query",
  ...Object.values(headers),
  ...Object.values(report),
  account,
]

function expectPrivate(value: unknown) {
  const json = JSON.stringify(value)
  for (const secret of secrets) expect(json).not.toContain(secret)
}

describe("Sentry privacy", () => {
  it("keeps the OAuth route and debugging coordinates without the exception's private inputs", () => {
    const file = "https://example.test/assets/index-Abcdef12.js"
    const event: ErrorEvent = {
      type: undefined,
      request: {
        url: callback,
        query_string: "search=private-query",
        headers,
        cookies: { session: headers.Cookie },
        data: report,
      },
      user: { id: account, email: report.contact },
      breadcrumbs: [{ message: callback, data: report }],
      extra: report,
      tags: { account },
      message: JSON.stringify(report),
      contexts: { trace: { ...spanContext, data: { account } } },
      exception: {
        values: [
          {
            type: "TypeError",
            value: `Failed to submit ${JSON.stringify(report)} at ${callback}`,
            stacktrace: {
              frames: [
                {
                  filename: `${file}?private-query#private-fragment`,
                  lineno: 10,
                  colno: 20,
                  vars: report,
                },
                { filename: "worker.js", abs_path: "/worker.js", lineno: 30, colno: 40 },
              ],
            },
          },
        ],
      },
      debug_meta: {
        images: [
          { type: "sourcemap", code_file: `${file}?private-query`, debug_id: "browser-debug-id" },
          { type: "sourcemap", code_file: "/worker.js", debug_id: "worker-debug-id" },
        ],
      },
    }
    const hint: EventHint = {
      attachments: [{ filename: "report.json", data: JSON.stringify(report) }],
    }

    const clean = scrubSentryError(event, hint)

    expectPrivate([clean, hint.attachments])
    expect(clean.request).toEqual({ url: "/api/auth/:provider/callback" })
    expect(clean.contexts?.trace).toEqual(spanContext)
    expect(clean.exception?.values?.[0]?.stacktrace?.frames).toEqual([
      { filename: file, lineno: 10, colno: 20 },
      { filename: "worker.js", abs_path: "/worker.js", lineno: 30, colno: 40 },
    ])
    expect(clean.debug_meta?.images).toEqual([
      { type: "sourcemap", code_file: file, debug_id: "browser-debug-id" },
      { type: "sourcemap", code_file: "/worker.js", debug_id: "worker-debug-id" },
    ])
  })

  it.each([
    ["https://example.test/cards/BP01-001?q=private-query#private-fragment", "/cards/BP01-001"],
    ["/sets?ed=en", "/sets"],
    [`/api/account/${account}`, "/api/account"],
    [`/api/account/decks/${account}`, "/api/account/decks"],
    [`/decks/${account}`, "/decks"],
    [`/DECKS/${account}`, "/decks"],
    [
      `/cards/BP01-001/${"Aa0_-".repeat(4)}/reporter%40example.test`,
      "/cards/BP01-001/[redacted]/[redacted]",
    ],
  ])("scrubs the error request URL %s to %s", (url, expected) => {
    const event = scrubSentryError({ type: undefined, request: { url } }, {})

    expect(event.request).toEqual({ url: expected })
    expectPrivate(event)
  })

  it("keeps diagnostic text and custom error types after redacting private text", () => {
    const base64url = "Aa0_-".repeat(4)
    const hex = "a1".repeat(10)
    const message = `Fetch failed: ${callback} retry with ${report.contact} ${base64url} ${hex}`
    const error = scrubSentryError(
      {
        type: undefined,
        message,
        exception: {
          values: [
            {
              type: "SnapshotVerificationFailure",
              value:
                "Retry /cdn/index.json?trace=private-query#private-fragment or next.js#private-fragment " +
                "for accountId=short-private-id with Authorization: Bearer short-password",
            },
          ],
        },
      },
      {},
    )

    expectPrivate(error)
    expect(error.message).toBe(
      "Fetch failed: https://example.test/api/auth/:provider/callback retry with [redacted] [redacted] [redacted]",
    )
    expect(error.exception?.values).toEqual([
      {
        type: "SnapshotVerificationFailure",
        value: "Retry /cdn/index.json or /next.js for [redacted] with [redacted]",
      },
    ])
    expect(JSON.stringify(error)).not.toContain("short-private-id")
    expect(JSON.stringify(error)).not.toContain("short-password")
  })

  it("removes report payloads and encoded contact details from a diagnostic string", () => {
    const event = scrubSentryError(
      {
        type: undefined,
        message: `Failed to fetch /users/reporter%40example.test then submit ${JSON.stringify(report)}`,
      },
      {},
    )
    expect(event.message).toBe("Failed to fetch /users/[redacted] then submit [redacted]")
    expectPrivate(event)

    const partial = scrubSentryError(
      { type: undefined, message: `Bad report: contact=${report.description}` },
      {},
    )
    expect(partial.message).toBe("Bad report: [redacted]")
    expectPrivate(partial)
  })

  it("discards URL parameters and fragments even when they contain brackets and quotes", () => {
    const event = scrubSentryError(
      {
        type: undefined,
        message:
          "See https://react.dev/errors/31?args[]=private-react-detail " +
          "/cards?filter[a]=private-filter /decks?q=(private-query)#[private-fragment] " +
          "/settings#'private-fragment' /?search={private-query} " +
          "/cards/(preview)#[private-fragment] http://[::1]/cards?q=(private-query)",
      },
      {},
    )
    expect(event.message).toBe(
      "See https://react.dev/errors/31 /cards /decks /settings / /cards/(preview) http://[::1]/cards",
    )
  })

  it("masks Unicode and encoded emails while keeping ordinary code and state diagnostics", () => {
    const event = scrubSentryError(
      {
        type: undefined,
        message:
          "HTTP error code: 500, invalid state: loading for 使用者@例え.jp and mail%40example.test",
      },
      {},
    )
    expect(event.message).toBe(
      "HTTP error code: 500, invalid state: loading for [redacted] and [redacted]",
    )
  })

  it("limits the message after removing a secret across the length boundary", () => {
    const text = `${"x ".repeat(120)}1234567890abcdef1234 trailing detail`
    const event = scrubSentryError({ type: undefined, message: text }, {})
    expect(event.message).toBe(`${"x ".repeat(120)}[redacted]`)
  })

  it("keeps a message-only report useful without adding a placeholder exception", () => {
    const error = scrubSentryError({ type: undefined, message: "Snapshot load failed" }, {})
    expect(error.message).toBe("Snapshot load failed")
    expect(error.exception).toBeUndefined()
  })

  it("withholds free-form report text even when the event has no request body field", () => {
    const event = scrubSentryError(
      {
        type: undefined,
        request: { url: "https://example.test/api/card-reports/?source=private-query" },
        message: report.description,
        exception: { values: [{ type: "ReportSubmissionError", value: report.description }] },
      },
      {},
    )
    expect(event.request).toEqual({ url: "/api/card-reports/" })
    expect(event.message).toBeUndefined()
    expect(event.exception?.values).toEqual([{ type: "ReportSubmissionError" }])
    expectPrivate(event)
  })

  it("keeps only safe navigation, click and HTTP breadcrumb fields", () => {
    const click = scrubSentryBreadcrumb({
      category: "ui.click",
      timestamp: 2,
      message: `div > button#${account}[title="${report.contact}"]`,
      data: { "ui.component_name": report.description },
    })
    expect(click).toEqual({ category: "ui.click", timestamp: 2, message: "button" })

    const event = scrubSentryError(
      {
        type: undefined,
        breadcrumbs: [
          {
            category: "navigation",
            data: { from: `/decks/${account}?filter=private-query`, to: callback, headers },
          },
          ...(click ? [click] : []),
          ...["fetch", "xhr"].map((category) => ({
            category,
            message: report.description,
            data: {
              url: "/api/card-reports?source=private-query#private-fragment",
              method: "POST",
              status_code: 502,
              request_body_size: 45,
              body: report,
              headers,
              "url.query": "private-query",
              "url.fragment": "private-fragment",
            },
          })),
          { category: "console", message: report.description },
          { category: "ui.input", message: report.contact },
        ],
      },
      {},
    )

    expectPrivate(event)
    expect(event.breadcrumbs).toEqual([
      {
        category: "navigation",
        data: { from: "/decks", to: "https://example.test/api/auth/:provider/callback" },
      },
      { category: "ui.click", timestamp: 2, message: "button" },
      {
        category: "fetch",
        type: "http",
        data: { url: "/api/card-reports", method: "POST", status_code: 502 },
      },
      {
        category: "xhr",
        type: "http",
        data: { url: "/api/card-reports", method: "POST", status_code: 502 },
      },
    ])
  })

  it("keeps the DeckLog endpoint without a deck's lookup code", () => {
    const crumb = scrubSentryBreadcrumb({
      category: "fetch",
      data: { url: "https://decklog.bushiroad.com/system/app/api/view/AB123?extra=query" },
    })
    expect(crumb?.data).toEqual({ url: "https://decklog.bushiroad.com/system/app/api/view" })
  })

  it("keeps HTTP timing and normalized names without query, path IDs or nested span data", () => {
    const input = {
      ...spanContext,
      start_timestamp: 20,
      end_timestamp: 21,
      status: "ok" as const,
      is_segment: true,
      attributes: {
        "sentry.op": "http.server",
        "sentry.segment.name": callback,
        "http.response.status_code": 302,
        "http.request.header.cookie": headers.Cookie,
        "http.request.header.cf-access-jwt-assertion": headers["Cf-Access-Jwt-Assertion"],
        "http.request.method": "GET",
        "url.path": "/api/auth/discord/callback",
        "url.full": callback,
        "url.query": "search=private-query",
        "user.id": account,
        "http.request.body": JSON.stringify(report),
      },
    }

    const worker = scrubSentrySpan({ ...input, name: "GET" })
    const browser = scrubSentrySpan({
      ...input,
      name: "/decks/:deckId",
      attributes: {
        ...input.attributes,
        "sentry.op": "navigation",
        "sentry.segment.name.source": "route",
        "url.path": `/decks/${account}`,
        "browser.web_vital.fcp.value": 125,
        "browser.web_vital.lcp.element": report.contact,
      },
    })
    const httpClient = {
      ...input,
      name: "GET localhost",
      is_segment: false,
      attributes: {
        "sentry.op": "http.client",
        "http.request.method": "GET",
        "url.full": `${location.origin}/api/account/decks/${account}?query=private-query#private-fragment`,
      },
    }
    const sameOrigin = scrubSentrySpan(httpClient, location.origin)
    const external = scrubSentrySpan(
      {
        ...httpClient,
        attributes: { ...httpClient.attributes, "url.full": callback },
      },
      location.origin,
    )

    expectPrivate([worker, browser, sameOrigin, external])
    expect(worker).toMatchObject({
      name: "GET /api/auth/:provider/callback",
      ...spanContext,
      end_timestamp: 21,
    })
    expect(worker.attributes["http.response.status_code"]).toBe(302)
    expect(browser.name).toBe("/decks/:deckId")
    expect(browser.attributes["browser.web_vital.fcp.value"]).toBe(125)
    expect(sameOrigin.name).toBe("GET /api/account/decks")
    expect(external.name).toBe("GET external")
    expect(browser.attributes["sentry.op"]).toBe("navigation")
  })

  it("uses an empty span when an SDK attribute cannot be read", () => {
    const span = scrubSentrySpan({
      ...spanContext,
      name: callback,
      start_timestamp: 3,
      status: "error",
      is_segment: true,
      attributes: {
        get "sentry.op"(): string {
          throw new Error(report.contact)
        },
      },
    })
    expectPrivate(span)
    expect(span).toMatchObject({ ...spanContext, name: "span", attributes: {} })
  })

  it("cleans the envelope's trace baggage before the mock transport receives it", async () => {
    const envelopes: Envelope[] = []
    const client = new BrowserClient({
      stackParser: defaultStackParser,
      dsn: "https://01234567890123456789012345678901@example.test/1",
      integrations: [sentryPrivacyIntegration],
      transport: () => ({
        send: (envelope) => {
          envelopes.push(envelope)
          return Promise.resolve({ statusCode: 200 })
        },
        flush: () => Promise.resolve(true),
      }),
    })
    client.init()

    await client.sendEnvelope(
      createEnvelope(
        {
          trace: {
            ...spanContext,
            public_key: "public",
            sampled: "true",
            transaction: callback,
            user_segment: account,
          },
        },
        [],
      ),
    )

    expectPrivate(envelopes)
    expect(envelopes[0]?.[0].trace).toEqual({
      trace_id: spanContext.trace_id,
      public_key: "public",
      sampled: "true",
    })
  })
})

describe("Sentry sampling", () => {
  it("enables all development traces and takes the production rate from configuration", () => {
    expect(sentrySampleRate("local")).toBe(0)
    expect(sentrySampleRate("dev", "0")).toBe(1)
    expect(sentrySampleRate("prod")).toBe(0.2)
    expect(sentrySampleRate("prod", "")).toBe(0.2)
    expect(sentrySampleRate("prod", " ")).toBe(0)
    expect(sentrySampleRate("prod", "0.35")).toBe(0.35)
    expect(sentrySampleRate("prod", "0")).toBe(0)
    expect(() => sentrySampleRate("prod", "1.1")).toThrow("SVE_SENTRY_PROD_SAMPLE_RATE")
    expect(sentrySampleRate("prod", "20%", "useDefault")).toBe(0.2)
  })
})
