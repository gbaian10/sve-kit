import {
  ACCOUNT_DELETE_CONFIRMATION,
  ACCOUNT_PATH,
  AUTH_PATH,
  DECK_SHARE_PATH,
  type Identity,
  normalizedNickname,
  type Provider,
  providerOf,
} from "../domain/accounts"
import { activeSession, type Session, sessionArgs } from "./account-db"
import { BodyFormatError, readJsonBody } from "./body"
import { cloudDecks, deckOf, json, listDecks, problem, readShare } from "./cloud-decks"
import { type D1Database, d1Database } from "./db"
import {
  availableProviders,
  clearSession,
  finishOAuth,
  type OAuthEnv,
  oauthResult,
  sessionOf,
  startOAuth,
} from "./oauth"

interface Limiter {
  limit(input: { key: string }): Promise<{ success: boolean }>
}

export interface AccountsEnv extends OAuthEnv {
  ACCOUNT_AUTH_LIMITER?: Limiter
  ACCOUNT_WRITE_LIMITER?: Limiter
  DECK_SHARE_READ_LIMITER?: Limiter
}

async function limited(limiter: Limiter | undefined, key: string): Promise<boolean> {
  return limiter !== undefined && !(await limiter.limit({ key })).success
}

function identities(db: D1Database, session: Session) {
  return db
    .prepare(
      `
    SELECT provider, name, email FROM account_identities
    WHERE account_id = ? AND ${activeSession} ORDER BY provider
  `,
    )
    .bind(session.id, ...sessionArgs(session))
    .all<Identity>()
}

function accountDetails(db: D1Database, session: Session) {
  return db
    .prepare(
      `
    SELECT nickname, created_at AS createdAt FROM accounts WHERE id = ? AND ${activeSession}
  `,
    )
    .bind(session.id, ...sessionArgs(session))
    .first<{ nickname: string; createdAt: number }>()
}

async function exportAccount(db: D1Database, session: Session): Promise<Response> {
  const account = await accountDetails(db, session)
  if (account === null) return problem(401)
  const [links, decks, shares] = await Promise.all([
    identities(db, session),
    listDecks(db, session),
    db
      .prepare(
        `
      SELECT code, payload FROM account_deck_shares WHERE account_id = ? AND ${activeSession} ORDER BY code
    `,
      )
      .bind(session.id, ...sessionArgs(session))
      .all<{ code: string; payload: string }>(),
  ])
  return json({
    account: {
      id: session.id,
      nickname: account.nickname,
      createdAt: new Date(account.createdAt).toISOString(),
      identities: links.results,
    },
    decks: decks.results.map((row) => deckOf(row).deck),
    shares: shares.results.map((row) => ({
      code: row.code,
      deck: JSON.parse(row.payload) as unknown,
    })),
  })
}

async function unlinkIdentity(
  db: D1Database,
  session: Session,
  provider: Provider,
): Promise<Response> {
  const auth = sessionArgs(session)
  const unlinkable = `${activeSession}
    AND EXISTS (SELECT 1 FROM account_identities WHERE account_id = ? AND provider = ?)
    AND (SELECT count(*) FROM account_identities WHERE account_id = ?) > 1`
  const unlinkArgs = [...auth, session.id, provider, session.id] as const
  // Read the reason and perform both writes in one transaction, before the identities can change.
  const [before] = await db.batch<{ total: number; matched: number }>([
    db
      .prepare(
        `SELECT count(*) AS total, count(CASE WHEN provider = ? THEN 1 END) AS matched
         FROM account_identities WHERE account_id = ? HAVING ${activeSession}`,
      )
      .bind(provider, session.id, ...auth),
    db
      .prepare(
        `DELETE FROM account_sessions WHERE account_id = ? AND token_hash <> ? AND ${unlinkable}`,
      )
      .bind(session.id, session.hash, ...unlinkArgs),
    db
      .prepare(
        `DELETE FROM account_identities WHERE account_id = ? AND provider = ? AND ${unlinkable}`,
      )
      .bind(session.id, provider, ...unlinkArgs),
  ])
  if (before === undefined) return problem(503)
  const row = before.results[0]
  if (row === undefined) return problem(401)
  if (row.matched === 0) return problem(404)
  return row.total < 2 ? problem(409) : json(null)
}

function signedOut() {
  const response = json(null)
  response.headers.set("Set-Cookie", clearSession)
  return response
}

async function accountRequest(
  request: Request,
  db: D1Database,
  env: AccountsEnv,
  path: string[],
): Promise<Response> {
  const method = request.method
  const session = await sessionOf(request, db)
  const [action, provider] = path
  if (method === "GET" && path.length === 0) {
    const [details, links] =
      session === null
        ? [null, null]
        : await Promise.all([accountDetails(db, session), identities(db, session)])
    return json({
      account:
        session !== null && details !== null && links.results.length > 0
          ? { id: session.id, nickname: details.nickname, identities: links.results }
          : null,
      providers: availableProviders(env),
    })
  }
  if (session === null || request.headers.get("X-Sve-Account") !== session.id) return problem(401)
  if (method !== "GET" && (await limited(env.ACCOUNT_WRITE_LIMITER, session.id)))
    return problem(429)
  if (method === "GET" && path.length === 1 && action === "export")
    return exportAccount(db, session)
  if (method === "POST" && path.length === 1 && action === "logout") {
    await db.prepare("DELETE FROM account_sessions WHERE token_hash = ?").bind(session.hash).run()
    return signedOut()
  }
  if (method === "PATCH" && path.length === 0) {
    const input = await readJsonBody(request.body, 1024)
    const nickname = normalizedNickname(
      typeof input === "object" && input !== null && "nickname" in input ? input.nickname : null,
    )
    if (nickname === null) return problem(400)
    const updated = await db
      .prepare(
        `UPDATE accounts SET nickname = ? WHERE id = ? AND ${activeSession} RETURNING nickname`,
      )
      .bind(nickname, session.id, ...sessionArgs(session))
      .first<{ nickname: string }>()
    return updated === null ? problem(401) : json(updated)
  }
  if (method === "DELETE" && path.length === 0) {
    const input = await readJsonBody(request.body, 1024)
    if (
      typeof input !== "object" ||
      input === null ||
      !("confirmation" in input) ||
      input.confirmation !== ACCOUNT_DELETE_CONFIRMATION
    )
      return problem(400)
    const deleted = await db
      .prepare(`DELETE FROM accounts WHERE id = ? AND ${activeSession} RETURNING id`)
      .bind(session.id, ...sessionArgs(session))
      .first()
    return deleted === null ? problem(401) : signedOut()
  }
  const linkedProvider = providerOf(provider)
  if (method === "DELETE" && path.length === 2 && action === "identities" && linkedProvider) {
    return unlinkIdentity(db, session, linkedProvider)
  }
  if (action === "decks") {
    const body = method === "GET" ? null : await readJsonBody(request.body, 64 * 1024)
    return cloudDecks(db, session, method, path.slice(1), body)
  }
  return problem(404)
}

export function isAccountsPath(path: string): boolean {
  return [ACCOUNT_PATH, AUTH_PATH, DECK_SHARE_PATH].some(
    (prefix) => path === prefix || path.startsWith(`${prefix}/`),
  )
}

export async function serveAccounts(
  request: Request,
  url: URL,
  path: string,
  binding: unknown,
  env: AccountsEnv,
): Promise<Response> {
  const db = d1Database(binding)
  if (db === null) return problem(503)
  const isCallback = path.startsWith(`${AUTH_PATH}/`) && path.endsWith("/callback")
  try {
    if (request.method !== "GET" && request.headers.get("Origin") !== url.origin)
      return problem(403)
    const address = request.headers.get("CF-Connecting-IP") ?? "local"
    if (path.startsWith(`${AUTH_PATH}/`)) {
      const parts = path.slice(AUTH_PATH.length + 1).split("/")
      const provider = providerOf(parts[0])
      if (parts.length !== 2 || provider === undefined) return problem(404)
      if (await limited(env.ACCOUNT_AUTH_LIMITER, address)) return oauthResult("rate")
      if (parts[1] === "callback" && request.method === "GET")
        return await finishOAuth(request, url, db, env, provider)
      if ((parts[1] === "login" || parts[1] === "link") && request.method === "POST") {
        const session = await sessionOf(request, db)
        if (parts[1] === "link" && url.searchParams.get("account") !== session?.id)
          return oauthResult("session")
        return await startOAuth(url, db, env, provider, session, parts[1] === "link")
      }
      return problem(405)
    }
    if (path.startsWith(`${DECK_SHARE_PATH}/`) && request.method === "GET") {
      if (await limited(env.DECK_SHARE_READ_LIMITER, address)) return problem(429)
      return await readShare(db, path.slice(DECK_SHARE_PATH.length + 1))
    }
    if (path === ACCOUNT_PATH || path.startsWith(`${ACCOUNT_PATH}/`)) {
      const tail = path.slice(ACCOUNT_PATH.length + 1)
      return await accountRequest(request, db, env, tail === "" ? [] : tail.split("/"))
    }
    return problem(404)
  } catch (error) {
    if (error instanceof BodyFormatError) return problem(400)
    // Provider URLs can carry authorization codes. Report the category without the request or error.
    console.error("accounts: request failed")
    return isCallback ? oauthResult("unavailable") : problem(503)
  }
}
