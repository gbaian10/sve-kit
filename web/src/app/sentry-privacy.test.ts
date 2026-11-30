import { createEnvelope, type Envelope, type ErrorEvent, type EventHint } from "@sentry/core"
import { BrowserClient, defaultStackParser } from "@sentry/react"
import { describe, expect, it } from "vitest"

import { sentrySampleRate } from "./sentry-config"
import { scrubSentryError, scrubSentrySpan, sentryPrivacyIntegration } from "./sentry-privacy"

const callback =
  "https://example.test/api/auth/discord/callback?code=single-use-code&state=private-state#private-fragment"
const report = { contact: "reporter@example.test", details: "private report contents" }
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
    expect(envelopes[0]?.[0]["trace"]).toEqual({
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
    expect(sentrySampleRate("prod", "0.35")).toBe(0.35)
    expect(sentrySampleRate("prod", "0")).toBe(0)
    expect(() => sentrySampleRate("prod", "1.1")).toThrow("SVE_SENTRY_PROD_SAMPLE_RATE")
    expect(sentrySampleRate("prod", "20%", "useDefault")).toBe(0.2)
  })
})
