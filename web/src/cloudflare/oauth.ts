import { AUTH_PATH, type Provider } from "../domain/accounts"
import { activeSession, type Session, sessionArgs } from "./account-db"
import { readJsonBody } from "./body"
import type { D1Database } from "./db"

interface Client {
  id: string
  secret: string
}
export interface OAuthEnv {
  GOOGLE_CLIENT_ID?: string
  GOOGLE_CLIENT_SECRET?: string
  DISCORD_CLIENT_ID?: string
  DISCORD_CLIENT_SECRET?: string
}

const providers = {
  google: {
    authorization: "https://accounts.google.com/o/oauth2/v2/auth",
    token: "https://oauth2.googleapis.com/token",
    identity: "https://openidconnect.googleapis.com/v1/userinfo",
    scope: "openid email profile",
  },
  discord: {
    authorization: "https://discord.com/oauth2/authorize",
    token: "https://discord.com/api/oauth2/token",
    identity: "https://discord.com/api/v10/users/@me",
    scope: "identify email",
  },
} as const

const SESSION = "__Host-sve-session"
const FLOW = "__Host-sve-oauth"
const FLOW_LIFETIME = 600
const SESSION_LIFETIME = 30 * 24 * 60 * 60
const TOKEN = /^[A-Za-z0-9_-]{43}$/

function base64url(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "")
}

function randomToken(): string {
  return base64url(crypto.getRandomValues(new Uint8Array(32)))
}

export async function digest(text: string): Promise<string> {
  return base64url(
    new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text))),
  )
}

function cookie(name: string, value: string, age: number): string {
  return `${name}=${value}; Max-Age=${String(age)}; Path=/; HttpOnly; Secure; SameSite=Lax`
}

export const clearSession = cookie(SESSION, "", 0)

function readCookie(request: Request, name: string): string | null {
  const entry = request.headers
    .get("Cookie")
    ?.split(";")
    .map((item) => item.trim())
    .find((item) => item.startsWith(`${name}=`))
  const value = entry?.slice(name.length + 1)
  return value !== undefined && TOKEN.test(value) ? value : null
}

export async function sessionOf(request: Request, db: D1Database): Promise<Session | null> {
  const token = readCookie(request, SESSION)
  if (token === null) return null
  const hash = await digest(token)
  const row = await db
    .prepare(
      `
    SELECT account_id AS id FROM account_sessions WHERE token_hash = ? AND expires_at > ?
  `,
    )
    .bind(hash, Date.now())
    .first<{ id: string }>()
  return row === null ? null : { id: row.id, hash }
}

function clientOf(env: OAuthEnv, provider: Provider): Client | null {
  const id = provider === "google" ? env.GOOGLE_CLIENT_ID : env.DISCORD_CLIENT_ID
  const secret = provider === "google" ? env.GOOGLE_CLIENT_SECRET : env.DISCORD_CLIENT_SECRET
  return id && secret ? { id, secret } : null
}

export function availableProviders(env: OAuthEnv): Provider[] {
  return (["google", "discord"] as const).filter((provider) => clientOf(env, provider) !== null)
}

function redirect(location: string, ...cookies: string[]): Response {
  const headers = new Headers({
    Location: location,
    "Cache-Control": "no-store",
    "Referrer-Policy": "no-referrer",
  })
  for (const value of cookies) headers.append("Set-Cookie", value)
  return new Response(null, { status: 303, headers })
}

export function oauthResult(result: string, ...cookies: string[]): Response {
  return redirect(`/account?result=${result}`, ...cookies)
}

function callbackUrl(url: URL, provider: Provider): string {
  return `${url.origin}${AUTH_PATH}/${provider}/callback`
}

export async function startOAuth(
  url: URL,
  db: D1Database,
  env: OAuthEnv,
  provider: Provider,
  session: Session | null,
  link: boolean,
): Promise<Response> {
  const client = clientOf(env, provider)
  if (client === null) return oauthResult("unavailable")
  if (link !== (session !== null)) return oauthResult("session")

  const state = randomToken()
  const browser = randomToken()
  const verifier = randomToken()
  const now = Date.now()
  const [stateHash, browserHash, challenge] = await Promise.all([
    digest(state),
    digest(browser),
    digest(verifier),
  ])
  await db.batch([
    db.prepare("DELETE FROM account_oauth_flows WHERE expires_at <= ?").bind(now),
    db.prepare("DELETE FROM account_sessions WHERE expires_at <= ?").bind(now),
    db
      .prepare(
        `
      INSERT INTO account_oauth_flows (state_hash, browser_hash, provider, verifier, link_session, expires_at)
      VALUES (?, ?, ?, ?, ?, ?)
    `,
      )
      .bind(
        stateHash,
        browserHash,
        provider,
        verifier,
        session?.hash ?? null,
        now + FLOW_LIFETIME * 1000,
      ),
  ])
  const authorization = new URL(providers[provider].authorization)
  authorization.search = new URLSearchParams({
    client_id: client.id,
    redirect_uri: callbackUrl(url, provider),
    response_type: "code",
    scope: providers[provider].scope,
    state,
    code_challenge: challenge,
    code_challenge_method: "S256",
  }).toString()
  if (provider === "google") authorization.searchParams.set("prompt", "select_account")
  return redirect(authorization.href, cookie(FLOW, browser, FLOW_LIFETIME))
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {}
}

/** A provider refusal, carrying only what is safe to log: the step, HTTP status and OAuth error code. */
class ProviderError extends Error {
  readonly step: "token" | "identity"
  readonly status: number
  readonly code: string
  constructor(step: "token" | "identity", status: number, code: string) {
    super(`OAuth ${step} request rejected`)
    this.step = step
    this.status = status
    this.code = code
  }
}

async function providerJson(
  step: "token" | "identity",
  url: string,
  init: RequestInit,
): Promise<Record<string, unknown>> {
  // eslint-disable-next-line no-restricted-globals -- OAuth exchanges run inside the Worker.
  const response = await fetch(url, {
    ...init,
    // Workers reject redirect: "error" with a TypeError; with "manual" a 3xx is not ok and fails below.
    redirect: "manual",
    signal: AbortSignal.timeout(8000),
  })
  if (!response.ok) {
    // RFC 6749 error codes (invalid_client, invalid_grant…) name the cause without echoing secrets.
    const body = record(await readJsonBody(response.body, 32 * 1024).catch(() => null))
    const code = typeof body["error"] === "string" ? body["error"] : ""
    throw new ProviderError(step, response.status, /^[a-z_]{1,40}$/.test(code) ? code : "unknown")
  }
  return record(await readJsonBody(response.body, 32 * 1024))
}

interface Profile {
  subject: string
  name: string
  email: string | null
}

async function exchange(
  url: URL,
  provider: Provider,
  client: Client,
  code: string,
  verifier: string,
): Promise<Profile> {
  const endpoints = providers[provider]
  const token = await providerJson("token", endpoints.token, {
    method: "POST",
    body: new URLSearchParams({
      client_id: client.id,
      client_secret: client.secret,
      grant_type: "authorization_code",
      code,
      code_verifier: verifier,
      redirect_uri: callbackUrl(url, provider),
    }),
  })
  const access = token["access_token"]
  if (typeof access !== "string" || access === "") throw new Error("Missing access token")
  const profile = await providerJson("identity", endpoints.identity, {
    headers: { Authorization: `Bearer ${access}` },
  })
  const subject = profile[provider === "google" ? "sub" : "id"]
  if (typeof subject !== "string" || !/^[A-Za-z0-9_-]{1,255}$/.test(subject))
    throw new Error("Missing provider subject")
  const displayName =
    provider === "google" ? profile["name"] : (profile["global_name"] ?? profile["username"])
  const name = typeof displayName === "string" ? displayName.trim().slice(0, 200) : ""
  const email = typeof profile["email"] === "string" ? profile["email"].slice(0, 320) : null
  return { subject, name, email }
}

async function linkIdentity(
  db: D1Database,
  session: Session,
  provider: Provider,
  profile: Profile,
): Promise<boolean> {
  const linked = await db
    .prepare(
      `
    INSERT INTO account_identities (provider, subject, account_id, name, email)
    SELECT ?, ?, ?, ?, ? WHERE ${activeSession}
    ON CONFLICT DO NOTHING
    RETURNING subject
  `,
    )
    .bind(
      provider,
      profile.subject,
      session.id,
      profile.name,
      profile.email,
      ...sessionArgs(session),
    )
    .first()
  return linked !== null
}

async function signIn(db: D1Database, provider: Provider, profile: Profile): Promise<Response> {
  const accountId = crypto.randomUUID()
  const token = randomToken()
  const hash = await digest(token)
  const now = Date.now()
  await db.batch([
    db
      .prepare(
        `
      INSERT INTO accounts (id, created_at, nickname)
      SELECT ?, ?, printf('Player %04d', abs(random() % 10000))
      WHERE NOT EXISTS (SELECT 1 FROM account_identities WHERE provider = ? AND subject = ?)
    `,
      )
      .bind(accountId, now, provider, profile.subject),
    db
      .prepare(
        `
      INSERT INTO account_identities (provider, subject, account_id, name, email)
      SELECT ?, ?, id, ?, ? FROM accounts WHERE id = ?
    `,
      )
      .bind(provider, profile.subject, profile.name, profile.email, accountId),
    db
      .prepare(
        `
      UPDATE account_identities SET name = ?, email = ? WHERE provider = ? AND subject = ?
    `,
      )
      .bind(profile.name, profile.email, provider, profile.subject),
    db
      .prepare(
        `
      INSERT INTO account_sessions (token_hash, account_id, expires_at)
      SELECT ?, account_id, ? FROM account_identities WHERE provider = ? AND subject = ?
    `,
      )
      .bind(hash, now + SESSION_LIFETIME * 1000, provider, profile.subject),
  ])
  return oauthResult("signed-in", cookie(FLOW, "", 0), cookie(SESSION, token, SESSION_LIFETIME))
}

export async function finishOAuth(
  request: Request,
  url: URL,
  db: D1Database,
  env: OAuthEnv,
  provider: Provider,
): Promise<Response> {
  const state = url.searchParams.get("state")
  const browser = readCookie(request, FLOW)
  if (state === null || !TOKEN.test(state) || browser === null) return oauthResult("state")
  const [stateHash, browserHash] = await Promise.all([digest(state), digest(browser)])
  const flow = await db
    .prepare(
      `
    DELETE FROM account_oauth_flows
    WHERE state_hash = ? AND browser_hash = ? AND provider = ? AND expires_at > ?
    RETURNING verifier, link_session
  `,
    )
    .bind(stateHash, browserHash, provider, Date.now())
    .first<{ verifier: string; link_session: string | null }>()
  if (flow === null) return oauthResult("state")

  const cleared = cookie(FLOW, "", 0)
  const code = url.searchParams.get("code")
  if (code === null || code === "" || code.length > 2048 || url.searchParams.has("error"))
    return oauthResult("cancelled", cleared)
  const client = clientOf(env, provider)
  if (client === null) return oauthResult("unavailable", cleared)
  const session = await sessionOf(request, db)
  if (flow.link_session !== (session?.hash ?? null)) return oauthResult("session", cleared)
  let profile: Profile
  try {
    profile = await exchange(url, provider, client, code, flow.verifier)
  } catch (error) {
    // The browser only sees a generic failure; the log keeps the cause, never the code or secrets.
    console.error(
      error instanceof ProviderError
        ? `oauth: ${provider} ${error.step} rejected status=${String(error.status)} error=${error.code}`
        : `oauth: ${provider} exchange failed: ${error instanceof Error ? error.name : "unknown"}`,
    )
    return oauthResult("provider", cleared)
  }
  if (session !== null) {
    const linked = await linkIdentity(db, session, provider, profile)
    return oauthResult(linked ? "linked" : "link-conflict", cleared)
  }
  return signIn(db, provider, profile)
}
