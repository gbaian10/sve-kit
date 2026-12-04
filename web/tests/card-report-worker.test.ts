// @vitest-environment node
import { generateKeyPairSync, verify } from "node:crypto"

import { afterEach, expect, it, vi } from "vitest"

import worker from "../src/cloudflare/worker"

const siteverify = "https://challenges.cloudflare.com/turnstile/v0/siteverify"
const githubInstallation = "https://api.github.com/app/installations/456/access_tokens"
const githubIssues = "https://api.github.com/repos/gbaian10/sve-kit/issues"
const report = {
  cardNo: "BP03-LDⓈ01EN",
  printingIntId: null,
  edition: "en",
  uiLanguage: "zh-TW",
  dataVersion: "preview-20261121T010000Z-0001",
  type: "translation",
  description: "Example wording",
  token: "XXXX.DUMMY.TOKEN.XXXX",
}
const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 })

function fixture({ secret = true, preVerificationLimit = true } = {}) {
  const verifyLimit = vi
    .fn<(input: { key: string }) => Promise<{ success: boolean }>>()
    .mockResolvedValue({ success: true })
  const limit = vi
    .fn<(input: { key: string }) => Promise<{ success: boolean }>>()
    .mockResolvedValue({ success: true })
  const upstream = vi.fn<typeof fetch>()
  vi.stubGlobal("fetch", upstream)
  const log = vi.spyOn(console, "error").mockImplementation(() => undefined)
  const entries = new Map<string, string>()
  const kv = {
    get: vi.fn((key: string) => Promise.resolve(entries.get(key) ?? null)),
    put: vi.fn((key: string, value: string, _options: { expirationTtl: number }) => {
      entries.set(key, value)
      return Promise.resolve()
    }),
  }
  const env: Parameters<typeof worker.fetch>[1] = {
    PREVIEW_BUCKET: {
      get: () => Promise.reject(new Error("Unexpected bucket access")),
      head: () => Promise.reject(new Error("Unexpected bucket access")),
    },
    ASSETS: { fetch: () => Promise.reject(new Error("Unexpected asset request")) },
    ...(secret ? { TURNSTILE_SECRET: "1x0000000000000000000000000000000AA" } : {}),
    REPORT_GITHUB_APP_ID: "123",
    REPORT_GITHUB_INSTALLATION_ID: "456",
    REPORT_GITHUB_PRIVATE_KEY: privateKey.export({ type: "pkcs8", format: "pem" }),
    ...(preVerificationLimit ? { CARD_REPORT_VERIFY_LIMITER: { limit: verifyLimit } } : {}),
    CARD_REPORT_LIMITER: { limit },
    CARD_REPORT_KV: kv,
  }
  const send = (body: object = report, source = "192.0.2.1") =>
    worker.fetch(
      new Request("https://dev.svekit.app/api/card-reports", {
        method: "POST",
        headers: { "Content-Type": "application/json", "CF-Connecting-IP": source },
        body: JSON.stringify(body),
      }),
      env,
      { waitUntil: () => undefined },
    )
  return { entries, kv, limit, log, send, upstream, verifyLimit }
}

function mockGitHubIssue(upstream: ReturnType<typeof fixture>["upstream"], number: number) {
  upstream
    .mockResolvedValueOnce(Response.json({ success: true }))
    .mockResolvedValueOnce(Response.json({ token: "test-installation-token" }, { status: 201 }))
    .mockResolvedValueOnce(Response.json({ number }, { status: 201 }))
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

it("rejects invalid fields before calling external services", async () => {
  const { log, send, upstream } = fixture()
  const invalidFields = [
    { cardNo: "../BP03-001" },
    { description: "Unexpected\u0000NUL" },
    { contact: "card@example.com\u202e" },
    { contact: "x".repeat(201) },
  ]
  for (const fields of invalidFields) {
    const response = await send({ ...report, ...fields })
    expect(response.status).toBe(400)
    expect(await response.json()).toEqual({ error: "invalid-report" })
  }
  expect(upstream).not.toHaveBeenCalled()
  expect(log.mock.calls).toEqual(invalidFields.map(() => ["card-report: fields"]))
})

it("refuses a report with a rejected Turnstile token", async () => {
  const { send, upstream, limit, log, verifyLimit } = fixture()
  upstream.mockResolvedValueOnce(Response.json({ success: false }))

  const response = await send()

  expect(response.status).toBe(403)
  expect(await response.json()).toEqual({ error: "verification-failed" })
  expect(upstream).toHaveBeenCalledExactlyOnceWith(siteverify, expect.anything())
  expect(verifyLimit).toHaveBeenCalledOnce()
  expect(limit).not.toHaveBeenCalled()
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: siteverify")
})

it("rate-limits verification attempts without contacting Siteverify", async () => {
  const { send, upstream, limit, log, verifyLimit } = fixture()
  verifyLimit.mockResolvedValueOnce({ success: false })

  const response = await send()

  expect(response.status).toBe(429)
  expect(await response.json()).toEqual({ error: "rate-limited" })
  expect(upstream).not.toHaveBeenCalled()
  expect(limit).not.toHaveBeenCalled()
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: verify-rate-limit")
})

it("refuses a report over the rate limit without contacting GitHub", async () => {
  const { send, upstream, limit, log } = fixture()
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  limit.mockResolvedValueOnce({ success: false })

  const response = await send()

  expect(response.status).toBe(429)
  expect(await response.json()).toEqual({ error: "rate-limited" })
  expect(upstream).toHaveBeenCalledExactlyOnceWith(siteverify, expect.anything())
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: rate-limit")
})

it.each([{ secret: false }, { preVerificationLimit: false }])(
  "reports missing configuration (%j) without calling external services",
  async (settings) => {
    const { log, send, upstream } = fixture(settings)

    const response = await send()

    expect(response.status).toBe(503)
    expect(await response.json()).toEqual({ error: "not-configured" })
    expect(upstream).not.toHaveBeenCalled()
    expect(log).toHaveBeenCalledExactlyOnceWith("card-report: configuration")
  },
)

it("opens a labeled issue with literal user text and keeps contact details in private KV", async () => {
  const { send, upstream, limit, kv } = fixture()
  vi.setSystemTime(new Date("2026-11-29T14:30:00Z"))
  upstream.mockImplementation(async (url, init) => {
    const request = new Request(url, init)
    const payload: unknown = await request.json()
    switch (url) {
      case siteverify:
        expect(payload).toEqual({
          secret: "1x0000000000000000000000000000000AA",
          response: report.token,
        })
        return Response.json({ success: true })
      case githubInstallation: {
        const jwt = request.headers.get("Authorization")?.replace(/^Bearer /u, "") ?? ""
        const [header, claims, signature] = jwt.split(".")
        if (!header || !claims || !signature) throw new Error("Missing signed JWT")
        expect(
          verify(
            "RSA-SHA256",
            Buffer.from(`${header}.${claims}`),
            publicKey,
            Buffer.from(signature, "base64url"),
          ),
        ).toBe(true)
        expect(payload).toEqual({ repositories: ["sve-kit"], permissions: { issues: "write" } })
        return Response.json({ token: "test-installation-token" }, { status: 201 })
      }
      case githubIssues:
        expect(request.headers.get("Authorization")).toBe("Bearer test-installation-token")
        expect(payload).toMatchObject({
          title: "[EN] BP03-LDⓈ01EN · translation",
          labels: ["card-report"],
        })
        expect(payload).toHaveProperty(
          "body",
          expect.stringContaining(
            "\n    @\u200bexample\n    ![image](https://example.com/image.png)\n    <img\tsrc=x>",
          ),
        )
        expect(payload).toHaveProperty(
          "body",
          expect.stringContaining(
            "https://en.shadowverse-evolve.com/cards/?cardno=BP03-LD%E2%93%8801EN",
          ),
        )
        expect(payload).toHaveProperty(
          "body",
          expect.stringContaining("聯絡方式：已提供（不公開）"),
        )
        expect(JSON.stringify(payload)).not.toContain("card@example.com")
        return Response.json({ number: 987 }, { status: 201 })
      default:
        throw new Error("Unexpected upstream request")
    }
  })

  const response = await send({
    ...report,
    description: "@example\r\n![image](https://example.com/image.png)\r<img\tsrc=x>",
    contact: " card@example.com ",
  })

  expect(response.status).toBe(201)
  expect(await response.json()).toEqual({ issueNumber: 987 })
  expect(limit.mock.calls[0]?.[0].key).toMatch(/^[A-Za-z0-9_-]{43}$/u)
  expect(kv.put).toHaveBeenCalledWith(
    "987",
    JSON.stringify({ contact: "card@example.com", createdAt: "2026-11-29T14:30:00.000Z" }),
    { expirationTtl: 5_184_000 },
  )
})

it("allows the 100th report, blocks another source, and opens again at midnight UTC", async () => {
  const { entries, kv, send, upstream } = fixture()
  vi.setSystemTime(new Date("2026-11-29T23:59:59Z"))
  entries.set("daily:2026-11-29", "99")
  mockGitHubIssue(upstream, 987)

  expect((await send()).status).toBe(201)
  expect(kv.put).toHaveBeenCalledExactlyOnceWith("daily:2026-11-29", "100", {
    expirationTtl: 172_800,
  })
  expect(upstream.mock.calls[2]?.[1]?.body).toEqual(expect.stringContaining("聯絡方式：未提供"))

  upstream.mockClear().mockResolvedValueOnce(Response.json({ success: true }))
  const blocked = await send(report, "192.0.2.2")
  expect(blocked.status).toBe(429)
  expect(await blocked.json()).toEqual({ error: "daily-limit-reached" })
  expect(upstream).toHaveBeenCalledExactlyOnceWith(siteverify, expect.anything())

  vi.setSystemTime(new Date("2026-11-30T00:00:00Z"))
  mockGitHubIssue(upstream, 988)
  expect((await send()).status).toBe(201)
  expect(entries.get("daily:2026-11-30")).toBe("1")
})

it("keeps the issue and counts the report when storing contact fails", async () => {
  const { entries, kv, log, send, upstream } = fixture()
  vi.setSystemTime(new Date("2026-11-29T14:30:00Z"))
  mockGitHubIssue(upstream, 987)
  kv.put.mockImplementation((key, value) => {
    if (key === "987")
      return Promise.reject(new Error("Storage failed for contact card@example.com"))
    entries.set(key, value)
    return Promise.resolve()
  })

  const response = await send({ ...report, contact: "card@example.com" })
  expect(response.status).toBe(201)
  expect(await response.json()).toEqual({ issueNumber: 987 })
  expect(entries.get("daily:2026-11-29")).toBe("1")
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: contact-store")
})

it("keeps the issue and its contact details when updating the count fails", async () => {
  const { entries, kv, log, send, upstream } = fixture()
  mockGitHubIssue(upstream, 987)
  kv.put.mockImplementation((key, value) => {
    if (key.startsWith("daily:")) return Promise.reject(new Error("Counter write unavailable"))
    entries.set(key, value)
    return Promise.resolve()
  })

  const response = await send({ ...report, contact: "card@example.com" })
  expect(response.status).toBe(201)
  expect(await response.json()).toEqual({ issueNumber: 987 })
  expect(entries.get("987")).toEqual(expect.stringContaining("card@example.com"))
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: daily-count-store")
})

it("does not contact GitHub if the daily count cannot be read", async () => {
  const { kv, send, upstream } = fixture()
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  kv.get.mockRejectedValueOnce(new Error("Counter read unavailable"))

  expect((await send()).status).toBe(502)
  expect(upstream).toHaveBeenCalledExactlyOnceWith(siteverify, expect.anything())
})

it("does not store report data if opening the issue fails", async () => {
  const { kv, send, upstream } = fixture()
  upstream
    .mockResolvedValueOnce(Response.json({ success: true }))
    .mockResolvedValueOnce(Response.json({ token: "test-installation-token" }, { status: 201 }))
    .mockResolvedValueOnce(new Response(null, { status: 502 }))

  expect((await send({ ...report, contact: "card@example.com" })).status).toBe(502)
  expect(kv.put).not.toHaveBeenCalled()
})
