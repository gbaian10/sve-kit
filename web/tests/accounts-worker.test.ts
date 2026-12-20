// @vitest-environment node
import { readFileSync } from "node:fs"
import { DatabaseSync, type SQLInputValue } from "node:sqlite"

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import worker from "../src/cloudflare/worker"
import type { Account, CloudDeck, Provider } from "../src/domain/accounts"
import { createDeck, renameDeck } from "../src/domain/deck/model"

const ORIGIN = "https://dev.svekit.app"
const MIGRATION = readFileSync(new URL("../migrations/0002_accounts.sql", import.meta.url), "utf8")
const NICKNAMES = readFileSync(
  new URL("../migrations/0003_account_nicknames.sql", import.meta.url),
  "utf8",
)
type Env = Parameters<typeof worker.fetch>[1]
type Device = { cookie: string; account: string }
type Result = { version: string }
let sqlite: DatabaseSync
let env: Env

function statement(query: string, args: SQLInputValue[] = []) {
  const rows = () => sqlite.prepare(query).all(...args)
  const result = () => ({ results: rows() })
  return {
    bind: (...values: SQLInputValue[]) => statement(query, values),
    result,
    first: () => Promise.resolve(rows()[0] ?? null),
    all: () => Promise.resolve(result()),
    run: () => Promise.resolve(sqlite.prepare(query).run(...args)),
  }
}

async function call(path: string, init: RequestInit = {}, device?: Device): Promise<Response> {
  const headers = new Headers(init.headers)
  if (!headers.has("Origin")) headers.set("Origin", ORIGIN)
  if (device) {
    headers.set("Cookie", device.cookie)
    headers.set("X-Sve-Account", device.account)
  }
  return worker.fetch(new Request(`${ORIGIN}${path}`, { ...init, headers }), env, {
    waitUntil() {},
  })
}

async function json<T>(response: Response): Promise<T> {
  expect(response.ok).toBe(true)
  expect(response.headers.get("Cache-Control")).toBe("no-store")
  return (await response.json()) as T
}

const sessionRequest = (device?: Device) =>
  call("/api/account", {}, device).then(json<{ account: Account | null }>)
const cookieOf = (response: Response, name: string) =>
  response.headers
    .getSetCookie()
    .find((cookie) => cookie.startsWith(name))
    ?.split(";")[0] ?? ""
const save = (device: Device, deck: ReturnType<typeof createDeck>, previous: string | null) =>
  call(
    `/api/account/decks/${deck.id}`,
    { method: "PUT", body: JSON.stringify({ deck, previous }) },
    device,
  )
const list = (device: Device) => call("/api/account/decks", {}, device).then(json<CloudDeck[]>)

async function authorization(provider: Provider, device?: Device) {
  const action = device ? `link?account=${device.account}` : "login"
  const started = await call(`/api/auth/${provider}/${action}`, { method: "POST" }, device)
  expect(started.status).toBe(303)
  const authorize = new URL(started.headers.get("Location") ?? "")
  expect(authorize.searchParams.get("code_challenge_method")).toBe("S256")
  expect(started.headers.get("Set-Cookie")).toContain("Path=/; HttpOnly; Secure; SameSite=Lax")
  const browser = cookieOf(started, "__Host-sve-oauth=")
  const headers = { Cookie: device ? `${browser}; ${device.cookie}` : browser }
  const callback = new URL(`/api/auth/${provider}/callback`, ORIGIN)
  callback.searchParams.set("state", authorize.searchParams.get("state") ?? "")
  return { callback, headers, authorize }
}

async function finish(
  provider: Provider,
  subject: string,
  device?: Device,
  email = "shared@example.test",
) {
  const { callback, headers, authorize } = await authorization(provider, device)
  let exchangeVerified = false
  vi.stubGlobal("fetch", async (input: string, init: RequestInit) => {
    const target = new URL(input)
    // Workers throw on redirect: "error", so provider requests must stay on "manual".
    expect(init.redirect).toBe("manual")
    if (target.pathname.endsWith("/token")) {
      const params = init.body as URLSearchParams
      expect(params.get("redirect_uri")).toBe(`${ORIGIN}${callback.pathname}`)
      const verifier = params.get("code_verifier") ?? ""
      const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier))
      expect(Buffer.from(hash).toString("base64url")).toBe(
        authorize.searchParams.get("code_challenge"),
      )
      exchangeVerified = true
      return Response.json({ access_token: "test-access" })
    }
    expect(new Headers(init.headers).get("Authorization")).toBe("Bearer test-access")
    return Response.json({
      sub: subject,
      id: subject,
      name: subject,
      username: subject,
      email,
    })
  })
  callback.searchParams.set("code", "synthetic-authorization")
  const response = await call(callback.pathname + callback.search, { headers })
  expect(exchangeVerified).toBe(true)
  return response
}

async function signIn(provider: Provider, subject: string): Promise<Device> {
  const response = await finish(provider, subject)
  expect(response.headers.get("Location")).toBe("/account?result=signed-in")
  const device = { cookie: cookieOf(response, "__Host-sve-session="), account: "" }
  device.account = (await sessionRequest(device)).account?.id ?? ""
  expect(device.account).toBeTruthy()
  return device
}

function deck(name: string) {
  return createDeck(
    { name, edition: "jp", format: "standard", basis: { kind: "class", classCode: "neutral" } },
    new Date(),
  )
}

beforeEach(() => {
  sqlite = new DatabaseSync(":memory:")
  sqlite.exec(MIGRATION)
  sqlite.exec(NICKNAMES)
  const DB = {
    prepare: statement,
    batch: (statements: ReturnType<typeof statement>[]) => {
      sqlite.exec("BEGIN")
      try {
        const result = statements.map((item) => item.result())
        sqlite.exec("COMMIT")
        return Promise.resolve(result)
      } catch (error) {
        sqlite.exec("ROLLBACK")
        throw error
      }
    },
  }
  env = {
    DB,
    GOOGLE_CLIENT_ID: "synthetic-google-id",
    GOOGLE_CLIENT_SECRET: "synthetic-google-test",
    DISCORD_CLIENT_ID: "synthetic-discord-id",
    DISCORD_CLIENT_SECRET: "synthetic-discord-test",
    PREVIEW_BUCKET: { get: () => Promise.resolve(null), head: () => Promise.resolve(null) },
    ASSETS: { fetch: () => Promise.resolve(new Response(null, { status: 404 })) },
  }
})

afterEach(() => {
  vi.unstubAllGlobals()
  sqlite.close()
})

describe("Worker accounts", () => {
  it("rejects invalid and replayed OAuth state before requesting provider credentials", async () => {
    const { callback, headers } = await authorization("google")
    const upstream = vi.fn()
    vi.stubGlobal("fetch", upstream)
    callback.searchParams.set("error", "access_denied")
    expect((await call(callback.pathname + callback.search)).headers.get("Location")).toBe(
      "/account?result=state",
    )
    expect(
      (await call(callback.pathname + callback.search, { headers })).headers.get("Location"),
    ).toBe("/account?result=cancelled")
    expect(
      (await call(callback.pathname + callback.search, { headers })).headers.get("Location"),
    ).toBe("/account?result=state")
    expect(upstream).not.toHaveBeenCalled()
    expect(
      (
        await call("/api/auth/google/login", {
          method: "POST",
          headers: { Origin: "https://elsewhere.test" },
        })
      ).status,
    ).toBe(403)
  })

  it("links providers to one account and prevents removal of its last sign-in method", async () => {
    const google = await signIn("google", "player")
    const other = await signIn("discord", "other")
    expect(other.account).not.toBe(google.account)
    expect((await finish("discord", "other", google)).headers.get("Location")).toBe(
      "/account?result=link-conflict",
    )
    expect(
      (await finish("discord", "player", google, "discord@example.test")).headers.get("Location"),
    ).toBe("/account?result=linked")
    expect((await sessionRequest(google)).account?.identities.map(({ email }) => email)).toEqual([
      "discord@example.test",
      "shared@example.test",
    ])
    const discord = await signIn("discord", "player")
    expect(discord.account).toBe(google.account)
    const unlink = (provider: Provider) =>
      call(`/api/account/identities/${provider}`, { method: "DELETE" }, google)
    expect((await unlink("discord")).status).toBe(200)
    expect((await sessionRequest(discord)).account).toBeNull()
    const laptop = await signIn("google", "player")
    expect((await unlink("discord")).status).toBe(404)
    expect((await unlink("google")).status).toBe(409)
    expect((await sessionRequest(laptop)).account?.id).toBe(google.account)
    expect(
      (await sessionRequest(google)).account?.identities.map(({ provider }) => provider),
    ).toEqual(["google"])
  })

  it("keeps one provider when both unlink requests arrive together", async () => {
    const owner = await signIn("google", "player")
    expect((await finish("discord", "player", owner)).headers.get("Location")).toBe(
      "/account?result=linked",
    )
    const responses = await Promise.all(
      ["google", "discord"].map((provider) =>
        call(`/api/account/identities/${provider}`, { method: "DELETE" }, owner),
      ),
    )
    expect(responses.map(({ status }) => status).sort((a, b) => a - b)).toEqual([200, 409])
    expect((await sessionRequest(owner)).account?.identities).toHaveLength(1)
  })

  it("backfills nicknames without replacing existing accounts or their identities", () => {
    const db = new DatabaseSync(":memory:")
    try {
      db.exec(MIGRATION)
      db.exec(`
        INSERT INTO accounts (id, created_at) VALUES ('existing', 42);
        INSERT INTO account_identities (provider, subject, account_id, name)
          VALUES ('google', 'before-migration', 'existing', 'Original');
      `)
      db.exec(NICKNAMES)
      const row = db
        .prepare(
          `
        SELECT accounts.id, accounts.created_at, accounts.nickname, account_identities.subject
        FROM accounts JOIN account_identities ON account_identities.account_id = accounts.id
      `,
        )
        .get()
      expect(row).toMatchObject({
        id: "existing",
        created_at: 42,
        subject: "before-migration",
      })
      expect(row?.["nickname"]).toMatch(/^Player [0-9]{4}$/u)
    } finally {
      db.close()
    }
  })

  it("persists the default and validates, saves and exports a custom nickname", async () => {
    const player = await signIn("google", "player")
    const secondDevice = await signIn("google", "player")
    const defaultName = (await sessionRequest(player)).account?.nickname
    expect(defaultName).toMatch(/^Player [0-9]{4}$/u)
    expect((await sessionRequest(secondDevice)).account?.nickname).toBe(defaultName)

    const rename = (nickname: unknown, device = player) =>
      call("/api/account", { method: "PATCH", body: JSON.stringify({ nickname }) }, device)
    for (const nickname of [
      "",
      "  ",
      "A".repeat(33),
      "\tPlayer",
      "A\u0085B",
      "Nul\u0000",
      "A\u202eB",
      "A\u200bB",
      "A\u200cB",
      "A\u200dB",
      "😀\u200d😀",
      "A\u2060B",
      "\ufeffPlayer",
      42,
    ]) {
      expect((await rename(nickname)).status).toBe(400)
    }
    const stranger = await signIn("discord", "stranger")
    expect((await rename("Wrong account", { ...stranger, account: player.account })).status).toBe(
      401,
    )
    expect((await sessionRequest(player)).account?.nickname).toBe(defaultName)

    const emojiName = "Player 👩🏽‍💻"
    expect(await json(await rename(emojiName))).toEqual({ nickname: emojiName })
    const nickname = "𠮷".repeat(32)
    expect(await json(await rename(`  ${nickname}  `))).toEqual({ nickname })
    expect((await sessionRequest(secondDevice)).account?.nickname).toBe(nickname)
    expect(await json(await rename(nickname, stranger))).toEqual({ nickname })
    const exported = await call("/api/account/export", {}, player).then(json)
    expect(exported).toMatchObject({ account: { id: player.account, nickname } })
    expect((await sessionRequest(await signIn("google", "player"))).account?.nickname).toBe(
      nickname,
    )
  })

  it("accepts one of two devices writing the same version and keeps private decks isolated", async () => {
    const phone = await signIn("google", "owner")
    const computer = await signIn("google", "owner")
    const visitor = await signIn("google", "visitor")
    const original = deck("Original")
    const { version } = await json<Result>(await save(phone, original, null))
    expect((await list(computer))[0]?.version).toBe(version)
    expect(await list(visitor)).toEqual([])
    expect((await save(visitor, original, version)).status).toBe(409)
    const edits = await Promise.all([
      save(phone, renameDeck(original, "Phone", new Date()), version),
      save(computer, renameDeck(original, "Desktop", new Date()), version),
    ])
    expect(edits.map((response) => response.status).sort((a, b) => a - b)).toEqual([200, 409])
    const winner = edits[0].ok ? "Phone" : "Desktop"
    const stored = (await list(computer))[0]
    expect(stored?.deck.name).toBe(winner)
    expect(stored?.version).not.toBe(version)
    expect(
      (
        await call(
          `/api/account/decks/${original.id}`,
          {
            method: "DELETE",
            body: JSON.stringify({ previous: version }),
          },
          phone,
        )
      ).status,
    ).toBe(409)
  })

  it("keeps existing oversized decks and shares readable while rejecting new writes", async () => {
    const owner = await signIn("google", "owner")
    const original = deck("Original")
    const { version } = await json<Result>(await save(owner, original, null))
    const legacy = { ...original, name: "🃏".repeat(51) }
    const sharePath = `/api/account/decks/${original.id}/share`
    const share = () =>
      call(sharePath, { method: "POST", body: JSON.stringify({ previous: version }) }, owner)

    expect((await save(owner, legacy, version)).status).toBe(400)
    expect(
      (
        await call(
          "/api/account/decks/import",
          { method: "POST", body: JSON.stringify(legacy) },
          owner,
        )
      ).status,
    ).toBe(400)

    sqlite
      .prepare("UPDATE account_decks SET payload = ? WHERE id = ?")
      .run(JSON.stringify(legacy), original.id)
    expect(await list(owner)).toEqual([{ version, deck: legacy }])
    expect((await share()).status).toBe(400)
    const { name, edition, format, basis, leader, main, evolve, side } = legacy
    const legacyShare = { name, edition, format, basis, leader, main, evolve, side }
    sqlite
      .prepare(
        "INSERT INTO account_deck_shares (code, account_id, deck_id, version, payload) VALUES (?, ?, ?, ?, ?)",
      )
      .run("ABC234", owner.account, original.id, version, JSON.stringify(legacyShare))
    expect(await call("/api/deck-shares/ABC234").then(json)).toEqual(legacyShare)
    expect(await share().then(json)).toEqual({ code: "ABC234" })
  })

  it("retries local imports without duplication, preserves colliding decks, and shares immutable versions", async () => {
    const owner = await signIn("google", "owner")
    const original = deck("Cloud")
    const first = await json<Result>(await save(owner, original, null))
    const share = (version: string) =>
      call(
        `/api/account/decks/${original.id}/share`,
        {
          method: "POST",
          body: JSON.stringify({ previous: version }),
        },
        owner,
      ).then(json<{ code: string }>)
    const firstShare = await share(first.version)
    expect(firstShare.code).toMatch(/^[A-Z2-9]{6}$/)
    expect(await share(first.version)).toEqual(firstShare)
    const edited = renameDeck(original, "Edited cloud", new Date())
    const second = await json<Result>(await save(owner, edited, first.version))
    expect((await share(second.version)).code).not.toBe(firstShare.code)
    const linked = await call(`/api/deck-shares/${firstShare.code}`).then(
      json<Record<string, unknown>>,
    )
    expect(linked).toMatchObject({ name: "Cloud" })
    expect(linked).not.toHaveProperty("id")

    const local = { ...original, name: "Local" }
    const migrate = () =>
      call(
        "/api/account/decks/import",
        { method: "POST", body: JSON.stringify(local) },
        owner,
      ).then(json<{ id: string }>)
    const migrated = await migrate()
    expect(migrated.id).not.toBe(original.id)
    expect(await migrate()).toEqual(migrated)
    expect((await list(owner)).map(({ deck: item }) => item.name).sort()).toEqual([
      "Edited cloud",
      "Local",
    ])

    expect(
      (await call("/api/account/export", {}, owner).then(json<{ decks: unknown[] }>)).decks,
    ).toHaveLength(2)
    const otherSession = await signIn("google", "owner")
    const removeAccount = (confirmation: string) =>
      call("/api/account", { method: "DELETE", body: JSON.stringify({ confirmation }) }, owner)
    expect((await call("/api/account", { method: "DELETE" }, owner)).status).toBe(400)
    expect((await removeAccount("delete")).status).toBe(400)
    expect((await removeAccount("DELETE ")).status).toBe(400)
    expect((await list(owner)).length).toBe(2)
    expect((await call(`/api/deck-shares/${firstShare.code}`)).status).toBe(200)
    expect((await removeAccount("DELETE")).status).toBe(200)
    expect((await sessionRequest(otherSession)).account).toBeNull()
    expect((await call(`/api/deck-shares/${firstShare.code}`)).status).toBe(404)
    expect(await list(await signIn("google", "owner"))).toEqual([])
    for (const table of ["account_decks", "account_deck_imports", "account_deck_shares"]) {
      expect(sqlite.prepare(`SELECT count(*) AS count FROM ${table}`).get()?.["count"]).toBe(0)
    }
  })
})

describe("account boundary", () => {
  it("rejects a valid link flow from a different session before contacting the provider", async () => {
    const original = await signIn("google", "owner")
    const other = await signIn("google", "stranger")
    const { callback, headers } = await authorization("discord", original)
    const browserCookie = headers.Cookie.split(";")[0] ?? ""
    const upstream = vi.fn()
    vi.stubGlobal("fetch", upstream)
    callback.searchParams.set("code", "synthetic-link-code")
    const response = await call(callback.pathname + callback.search, {
      headers: { Cookie: `${browserCookie}; ${other.cookie}` },
    })
    expect(response.headers.get("Location")).toBe("/account?result=session")
    expect(upstream).not.toHaveBeenCalled()
    expect((await sessionRequest(original)).account?.identities).toHaveLength(1)
  })

  it("checks the owner on mutations and invalidates the current session on sign-out", async () => {
    const device = await signIn("google", "owner")
    const copy = deck("Private")
    const { version } = await json<Result>(await save(device, copy, null))
    const removePath = `/api/account/decks/${copy.id}`
    expect((await call(removePath, { method: "DELETE", body: "{}" }, device)).status).toBe(400)
    expect(
      (
        await call(
          removePath,
          {
            method: "DELETE",
            body: JSON.stringify({ previous: version }),
            headers: { Origin: "https://example.test" },
          },
          device,
        )
      ).status,
    ).toBe(403)
    expect(
      (
        await call(
          removePath,
          {
            method: "DELETE",
            body: JSON.stringify({ previous: version }),
          },
          { ...device, account: "incorrect-owner" },
        )
      ).status,
    ).toBe(401)
    expect(await list(device)).toHaveLength(1)
    await json<null>(
      await call(
        removePath,
        {
          method: "DELETE",
          body: JSON.stringify({ previous: version }),
        },
        device,
      ),
    )
    const logout = await call("/api/account/logout", { method: "POST" }, device)
    expect(logout.headers.get("Set-Cookie")).toContain("Max-Age=0")
    expect((await sessionRequest(device)).account).toBeNull()
    expect((await call("/api/account/export", {}, device)).status).toBe(401)
  })

  it("logs why a provider refused the exchange without echoing its body", async () => {
    const { callback, headers } = await authorization("google")
    vi.stubGlobal("fetch", () =>
      Promise.resolve(
        Response.json(
          { error: "invalid_client", error_description: "secret-ish" },
          { status: 401 },
        ),
      ),
    )
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined)
    callback.searchParams.set("code", "synthetic-authorization")
    const response = await call(callback.pathname + callback.search, { headers })
    expect(response.headers.get("Location")).toBe("/account?result=provider")
    expect(logged).toHaveBeenCalledWith(
      "oauth: google token rejected status=401 error=invalid_client",
    )
    expect(JSON.stringify(logged.mock.calls)).not.toContain("secret-ish")
    logged.mockRestore()
  })

  it("distinguishes OAuth unavailability, rate limiting and invalid share codes", async () => {
    delete env.DISCORD_CLIENT_SECRET
    const session = await call("/api/account").then(json<{ providers: Provider[] }>)
    expect(session.providers).toEqual(["google"])
    const discord = await call("/api/auth/discord/login", { method: "POST" })
    expect(discord.headers.get("Location")).toBe("/account?result=unavailable")
    expect((await call("/api/auth/unknown/login", { method: "POST" })).status).toBe(404)
    expect((await call("/api/auth/google/login")).status).toBe(405)
    expect((await call("/api/deck-shares/invalid")).status).toBe(404)
    env.ACCOUNT_AUTH_LIMITER = { limit: () => Promise.resolve({ success: false }) }
    env.DECK_SHARE_READ_LIMITER = { limit: () => Promise.resolve({ success: false }) }
    const limited = await call("/api/auth/google/login", { method: "POST" })
    expect(limited.headers.get("Location")).toBe("/account?result=rate")
    expect((await call("/api/deck-shares/ABC234")).status).toBe(429)
  })
})
