// @vitest-environment node
import { generateKeyPairSync, sign, verify } from "node:crypto"
import { readFileSync } from "node:fs"
import { DatabaseSync, type SQLInputValue } from "node:sqlite"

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
const issuer = "https://sve-report-test.cloudflareaccess.com"
const kid = "report-test-key"
const discord = "https://discord.com/api/webhooks/123/synthetic-secret"
const migration = readFileSync(
  new URL("../migrations/0004_card_reports.sql", import.meta.url),
  "utf8",
)
const deletionsMigration = readFileSync(
  new URL("../migrations/0005_card_report_deletions.sql", import.meta.url),
  "utf8",
)
const databases: DatabaseSync[] = []

function assertion(aud = "admin-audience", email = "maintainer@example.test") {
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url")
  const jwt = [
    encode({ alg: "RS256", kid }),
    encode({ iss: issuer, aud, email, exp: Math.floor(Date.now() / 1000) + 60 }),
  ].join(".")
  return {
    "Cf-Access-Jwt-Assertion": `${jwt}.${sign("RSA-SHA256", Buffer.from(jwt), privateKey).toString("base64url")}`,
  }
}

function fixture({ secret = true, preVerificationLimit = true, webhook = false } = {}) {
  const verifyLimit = vi
    .fn<(input: { key: string }) => Promise<{ success: boolean }>>()
    .mockResolvedValue({ success: true })
  const limit = vi
    .fn<(input: { key: string }) => Promise<{ success: boolean }>>()
    .mockResolvedValue({ success: true })
  const upstream = vi.fn<typeof fetch>().mockImplementation((url) => {
    if (url === `${issuer}/cdn-cgi/access/certs`)
      return Promise.resolve(
        Response.json({ keys: [{ ...publicKey.export({ format: "jwk" }), kid, alg: "RS256" }] }),
      )
    throw new Error("Unexpected upstream request")
  })
  vi.stubGlobal("fetch", upstream)
  const log = vi.spyOn(console, "error").mockImplementation(() => undefined)
  const sqlite = new DatabaseSync(":memory:")
  databases.push(sqlite)
  sqlite.exec(migration)
  sqlite.exec(deletionsMigration)
  function prepare(query: string, args: SQLInputValue[] = []) {
    const statement = sqlite.prepare(query)
    return {
      bind: (...values: SQLInputValue[]) => prepare(query, values),
      first: () => Promise.resolve(statement.get(...args) ?? null),
      all: () => Promise.resolve({ results: statement.all(...args) }),
      read: () => ({ results: statement.all(...args) }),
      run: () => Promise.resolve(statement.run(...args)),
    }
  }
  const db = {
    prepare,
    batch: (statements: ReturnType<typeof prepare>[]) => {
      sqlite.exec("BEGIN")
      try {
        const results = statements.map((statement) => statement.read())
        sqlite.exec("COMMIT")
        return Promise.resolve(results)
      } catch (cause) {
        sqlite.exec("ROLLBACK")
        throw cause
      }
    },
  }
  const env: Parameters<typeof worker.fetch>[1] = {
    PREVIEW_BUCKET: {
      get: () => Promise.reject(new Error("Unexpected bucket access")),
      head: () => Promise.reject(new Error("Unexpected bucket access")),
    },
    ASSETS: { fetch: () => Promise.resolve(new Response("Review shell")) },
    ACCESS_TEAM_DOMAIN: issuer,
    ACCESS_AUD: "site-audience",
    ADMIN_ACCESS_AUD: "admin-audience",
    ADMIN_EMAILS: " maintainer@example.test ",
    ...(webhook ? { REPORT_NOTIFY_WEBHOOK: discord } : {}),
    ...(secret ? { TURNSTILE_SECRET: "1x0000000000000000000000000000000AA" } : {}),
    REPORT_GITHUB_APP_ID: "123",
    REPORT_GITHUB_INSTALLATION_ID: "456",
    REPORT_GITHUB_PRIVATE_KEY: privateKey.export({ type: "pkcs8", format: "pem" }),
    ...(preVerificationLimit ? { CARD_REPORT_VERIFY_LIMITER: { limit: verifyLimit } } : {}),
    CARD_REPORT_LIMITER: { limit },
    DB: db,
  }
  const pending: Promise<unknown>[] = []
  const ctx = {
    waitUntil: (promise: Promise<unknown>) => {
      pending.push(promise)
    },
  }
  const send = (body: object = report, source = "192.0.2.1") =>
    worker.fetch(
      new Request("https://dev.svekit.app/api/card-reports", {
        method: "POST",
        headers: { "Content-Type": "application/json", "CF-Connecting-IP": source },
        body: JSON.stringify(body),
      }),
      env,
      ctx,
    )
  function admin(
    path = "/api/admin/reports",
    headers: Record<string, string> = assertion(),
    body?: object,
  ) {
    return worker.fetch(
      new Request(`https://dev.svekit.app${path}`, {
        headers: {
          Origin: "https://dev.svekit.app",
          "Content-Type": "application/json",
          ...headers,
        },
        ...(body === undefined ? {} : { method: "POST", body: JSON.stringify(body) }),
      }),
      { ...env, SVE_SITE_DEPLOY: "dev" },
      ctx,
    )
  }
  return { admin, ctx, env, limit, log, pending, send, sqlite, upstream, verifyLimit }
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  vi.useRealTimers()
  for (const db of databases.splice(0)) db.close()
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

it("refuses a verified report over the source limit", async () => {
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

it("stores the verified report and reports success before an optional Discord notification", async () => {
  const { send, upstream, sqlite, pending, log } = fixture({ webhook: true })
  const now = new Date("2026-11-29T14:30:00Z")
  vi.setSystemTime(now)
  upstream
    .mockResolvedValueOnce(Response.json({ success: true }))
    .mockRejectedValueOnce(new Error("Notification transport failed"))

  const response = await send({ ...report, contact: " card@example.com " })

  expect(response.status).toBe(201)
  expect(await response.json()).toEqual({ status: "pending" })
  expect(sqlite.prepare("SELECT * FROM card_reports").get()).toMatchObject({
    card_no: report.cardNo,
    printing_int_id: null,
    edition: report.edition,
    ui_language: report.uiLanguage,
    data_version: report.dataVersion,
    type: report.type,
    description: report.description,
    contact: "card@example.com",
    created_at: now.getTime(),
    status: "pending",
    source_hash: expect.stringMatching(/^[A-Za-z0-9_-]{43}$/u) as unknown,
    issue_number: null,
    processed_at: null,
  })
  expect(upstream.mock.calls.map(([url]) => url)).toEqual([siteverify, discord])
  expect(upstream.mock.calls[1]?.[1]?.body).toEqual(
    JSON.stringify({
      content: "有新回報：BP03-LDⓈ01EN · translation",
      allowed_mentions: { parse: [] },
    }),
  )
  await Promise.all(pending)
  expect(log).toHaveBeenCalledExactlyOnceWith("card-report: notify")
})

it("keeps the UTC daily limit after deletions and resumes with fresh IDs at midnight", async () => {
  const { admin, send, upstream, sqlite } = fixture()
  vi.setSystemTime(new Date("2026-11-29T23:59:59Z"))
  sqlite
    .prepare(
      `
    WITH RECURSIVE seed(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM seed WHERE n < 99)
    INSERT INTO card_reports (card_no, edition, ui_language, data_version, type, description, source_hash, created_at)
    SELECT 'BP03-001', 'jp', 'ja', 'test', 'other', 'test', 'test', ? FROM seed
  `,
    )
    .run(Date.now())
  upstream
    .mockResolvedValueOnce(Response.json({ success: true }))
    .mockResolvedValueOnce(Response.json({ success: true }))
  const responses = await Promise.all([send(), send(report, "192.0.2.2")])
  expect(responses.map(({ status }) => status).sort((a, b) => a - b)).toEqual([201, 429])
  expect(await responses.find(({ status }) => status === 429)?.json()).toEqual({
    error: "daily-limit-reached",
  })
  expect(sqlite.prepare("SELECT count(*) AS count FROM card_reports").get()?.["count"]).toBe(100)

  for (const id of [99, 100])
    expect((await admin(`/api/admin/reports/${String(id)}/discard`, assertion(), {})).status).toBe(
      200,
    )
  expect((await admin("/api/admin/reports/99", assertion(), {})).status).toBe(200)
  expect(
    (await admin("/api/admin/reports/delete-discarded", assertion(), { count: 1 })).status,
  ).toBe(200)
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  const blocked = await send()
  expect(blocked.status).toBe(429)
  expect(await blocked.json()).toEqual({ error: "daily-limit-reached" })

  vi.setSystemTime(new Date("2026-11-30T00:00:00Z"))
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  expect((await send()).status).toBe(201)
  expect(sqlite.prepare("SELECT max(id) AS id FROM card_reports").get()?.["id"]).toBe(101)
})

it("clears a processed contact at 60 days during a subsequent write and retains pending contacts", async () => {
  const { send, upstream, sqlite } = fixture()
  vi.setSystemTime(new Date("2026-11-29T23:59:59Z"))
  const cutoff = Date.now() - 60 * 86_400_000
  const seed = sqlite.prepare(`
    INSERT INTO card_reports (
      card_no, edition, ui_language, data_version, type, description, source_hash,
      created_at, contact, status, processed_at
    ) VALUES ('BP03-001', 'jp', 'ja', 'test', 'other', 'test', 'test', ?, ?, ?, ?)
  `)
  seed.run(cutoff, "expired", "discarded", cutoff)
  seed.run(cutoff, "one-ms-left", "discarded", cutoff + 1)
  seed.run(cutoff, "pending", "pending", null)
  upstream.mockResolvedValueOnce(Response.json({ success: true }))

  expect((await send()).status).toBe(201)
  expect(
    sqlite
      .prepare("SELECT contact FROM card_reports ORDER BY id")
      .all()
      .map((row) => row["contact"]),
  ).toEqual([null, "one-ms-left", "pending", null])
})

it.each([
  ["missing JWT", () => ({})],
  ["site-wide audience", () => assertion("site-audience")],
  ["email outside the allowlist", () => assertion("admin-audience", "reader@example.test")],
])("returns 404 for %s before serving the admin page or API", async (_reason, headers) => {
  const { admin } = fixture()
  for (const [path, body] of [
    ["/admin/reports", undefined],
    ["/api/admin/reports", undefined],
    ["/api/admin/reports/1/discard", {}],
    ["/api/admin/reports/1", {}],
    ["/api/admin/reports/delete-discarded", { count: 1 }],
  ] as const) {
    const response = await admin(path, headers(), body)
    expect(response.status).toBe(404)
    expect(response.body).toBeNull()
    expect(response.headers.get("X-Robots-Tag")).toBe("noindex")
  }
})

it("keeps admin closed without configuration, including on production and local Workers", async () => {
  const { ctx, env } = fixture()
  const page = new Request("https://dev.svekit.app/admin/reports", { headers: assertion() })
  expect((await worker.fetch(page, { ...env, ADMIN_ACCESS_AUD: "" }, ctx)).status).toBe(404)
  const { ADMIN_EMAILS: _adminEmails, ...withoutAdminEmails } = env
  expect((await worker.fetch(page, withoutAdminEmails, ctx)).status).toBe(404)
  for (const deployment of ["prod", "local"] as const) {
    const anonymous = new Request(page.url)
    expect(
      (await worker.fetch(anonymous, { ...env, SVE_SITE_DEPLOY: deployment }, ctx)).status,
    ).toBe(404)
  }
})

it("lists the newest pending reports first and allows discarding an unnumbered printing", async () => {
  const { admin, send, upstream } = fixture()
  upstream
    .mockResolvedValueOnce(Response.json({ success: true }))
    .mockResolvedValueOnce(Response.json({ success: true }))
  await send()
  await send({ ...report, cardNo: null, printingIntId: 123 })
  const page = await admin("/admin/reports")
  expect(page.status).toBe(200)
  expect(page.headers.get("Cache-Control")).toBe("no-store")
  expect(page.headers.get("X-Robots-Tag")).toBe("noindex")
  expect(await (await admin()).json()).toMatchObject({
    reports: [
      { id: 2, status: "pending", printingIntId: 123 },
      { id: 1, status: "pending", cardNo: report.cardNo },
    ],
  })
  expect((await admin("/api/admin/reports/2/discard", assertion(), {})).status).toBe(200)
  expect(await (await admin("/api/admin/reports?status=discarded")).json()).toMatchObject({
    reports: [
      { id: 2, status: "discarded", processedAt: expect.any(Number) as unknown, issueNumber: null },
    ],
  })
  expect(await (await admin()).json()).toMatchObject({ reports: [{ id: 1 }] })
})

it("deletes only discarded reports and checks the full count before bulk deletion", async () => {
  const { admin, sqlite } = fixture()
  sqlite.exec(`
    WITH RECURSIVE seed(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM seed WHERE n < 33)
    INSERT INTO card_reports (
      id, card_no, edition, ui_language, data_version, type, description, source_hash,
      created_at, status, issue_number, processed_at
    )
    SELECT n, 'BP03-001', 'jp', 'ja', 'test', 'other', 'test', 'test', 1795978800000,
      CASE n WHEN 1 THEN 'pending' WHEN 2 THEN 'published' ELSE 'discarded' END,
      CASE WHEN n = 2 THEN 987 END, CASE WHEN n > 1 THEN 1795978800000 END
    FROM seed
  `)

  const paginated = await admin("/api/admin/reports?status=discarded&before=4")
  expect(await paginated.json()).toMatchObject({ reports: [{ id: 3 }], discardedCount: 31 })
  const foreignHeaders = { ...assertion(), Origin: "https://another.example" }
  expect((await admin("/api/admin/reports/3", foreignHeaders, {})).status).toBe(403)
  expect(
    (await admin("/api/admin/reports/delete-discarded", foreignHeaders, { count: 31 })).status,
  ).toBe(403)
  for (const id of [1, 2])
    expect((await admin(`/api/admin/reports/${String(id)}`, assertion(), {})).status).toBe(404)

  const single = await admin("/api/admin/reports/3", assertion(), {})
  expect(await single.json()).toEqual({ deleted: 1 })
  expect(sqlite.prepare("SELECT id FROM card_reports WHERE id = 3").get()).toBeUndefined()
  const stale = await admin("/api/admin/reports/delete-discarded", assertion(), { count: 31 })
  expect(stale.status).toBe(409)
  expect(await stale.json()).toEqual({ error: "discarded-count-changed" })
  const bulk = await admin("/api/admin/reports/delete-discarded", assertion(), { count: 30 })
  expect(await bulk.json()).toEqual({ deleted: 30 })
  expect(
    sqlite.prepare("SELECT id, status, issue_number FROM card_reports ORDER BY id").all(),
  ).toEqual([
    { id: 1, status: "pending", issue_number: null },
    { id: 2, status: "published", issue_number: 987 },
  ])
})

it("publishes edited text once across concurrent and repeated requests and excludes the contact", async () => {
  const { admin, send, sqlite, upstream } = fixture()
  const contact = "card@example.com"
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  expect((await send({ ...report, contact })).status).toBe(201)
  const fallback = upstream.getMockImplementation()
  upstream.mockImplementation(async (url, init) => {
    if (url === githubInstallation) {
      const request = new Request(url, init)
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
      expect(await request.json()).toEqual({
        repositories: ["sve-kit"],
        permissions: { issues: "write" },
      })
      return Response.json({ token: "test-installation-token" }, { status: 201 })
    }
    if (url === githubIssues) {
      const request = new Request(url, init)
      const payload: unknown = await request.json()
      expect(request.headers.get("Authorization")).toBe("Bearer test-installation-token")
      expect(payload).toMatchObject({
        title: "Reviewed translation",
        labels: ["card-report"],
        body: expect.stringContaining(
          "\n    @\u200bexample\n    ![image](https://example.com/image.png)",
        ) as unknown,
      })
      expect(payload).toHaveProperty("body", expect.stringContaining("BP03-LD%E2%93%8801EN"))
      expect(JSON.stringify(payload)).not.toContain(contact)
      expect(JSON.stringify(payload)).not.toContain("聯絡方式")
      return Response.json({ number: 987 }, { status: 201 })
    }
    if (!fallback) throw new Error("Missing JWKS fixture")
    return fallback(url, init)
  })

  const url = "/api/admin/reports/1/publish"
  const draft = {
    title: "Reviewed translation",
    description: "@example\r\n![image](https://example.com/image.png)",
  }
  const responses = await Promise.all([
    admin(url, assertion(), draft),
    admin(url, assertion(), draft),
  ])
  expect(responses.map(({ status }) => status)).toContain(200)
  expect(await (await admin(url, assertion(), draft)).json()).toEqual({ issueNumber: 987 })
  expect(upstream.mock.calls.filter(([address]) => address === githubIssues)).toHaveLength(1)
  expect(
    sqlite.prepare("SELECT status, issue_number, processed_at, contact FROM card_reports").get(),
  ).toEqual({
    status: "published",
    issue_number: 987,
    processed_at: expect.any(Number) as unknown,
    contact,
  })
})

it("keeps the report pending and allows retry when GitHub rejects the issue", async () => {
  const { admin, send, upstream } = fixture()
  const fallback = upstream.getMockImplementation()
  const create = vi
    .fn<() => Promise<Response>>()
    .mockResolvedValueOnce(Response.json({ message: "Invalid issue" }, { status: 422 }))
    .mockResolvedValueOnce(Response.json({ number: 987 }, { status: 201 }))
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  await send()
  upstream.mockImplementation((url, init) => {
    if (url === githubInstallation)
      return Promise.resolve(Response.json({ token: "temporary" }, { status: 201 }))
    if (url === githubIssues) return create()
    if (!fallback) throw new Error("Missing JWKS fixture")
    return fallback(url, init)
  })
  const path = "/api/admin/reports/1/publish"
  const draft = { title: "Reviewed report", description: "Reviewed text" }

  const rejected = await admin(path, assertion(), draft)
  expect(rejected.status).toBe(502)
  expect(await rejected.json()).toEqual({ error: "issue-rejected" })
  expect(await (await admin()).json()).toMatchObject({
    reports: [{ id: 1, status: "pending", publishing: 0 }],
  })
  expect(await (await admin(path, assertion(), draft)).json()).toEqual({ issueNumber: 987 })
})

it("keeps the claim when GitHub does not confirm whether an issue was created", async () => {
  const { admin, send, upstream } = fixture()
  const fallback = upstream.getMockImplementation()
  upstream.mockResolvedValueOnce(Response.json({ success: true }))
  await send()
  upstream.mockImplementation((url, init) => {
    if (url === githubInstallation)
      return Promise.resolve(Response.json({ token: "temporary" }, { status: 201 }))
    if (url === githubIssues) return Promise.reject(new Error("Response lost after POST"))
    if (!fallback) throw new Error("Missing JWKS fixture")
    return fallback(url, init)
  })
  const path = "/api/admin/reports/1/publish"
  const draft = { title: "Reviewed report", description: "Reviewed text" }
  expect(await (await admin(path, assertion(), draft)).json()).toEqual({
    error: "publication-unconfirmed",
  })
  expect((await admin(path, assertion(), draft)).status).toBe(409)
  expect((await admin("/api/admin/reports/1/discard", assertion(), {})).status).toBe(409)
  expect(upstream.mock.calls.filter(([address]) => address === githubIssues)).toHaveLength(1)
})
