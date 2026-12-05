import { type CloudDeck, type SharedDeck, SHORT_CODE } from "../domain/accounts"
import { parseDeck } from "../domain/deck/parse"
import { withinDeckLimits } from "../domain/deck/share"
import type { Deck } from "../domain/deck/types"
import { activeSession, type Session, sessionArgs } from "./account-db"
import type { D1Database } from "./db"
import { digest } from "./oauth"

const ID = /^[A-Za-z0-9_-]{1,80}$/
const VERSION = /^[0-9a-f-]{36}$/
const ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ"
const LIMIT = 200

export function json(value: unknown, status = 200): Response {
  return Response.json(value, {
    status,
    headers: {
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
      "Referrer-Policy": "no-referrer",
    },
  })
}

export function problem(status: number): Response {
  return json({ status }, status)
}

function objectOf(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {}
}

export interface DeckRow {
  version: string
  payload: string
}

export function deckOf(row: DeckRow): CloudDeck {
  const deck = parseDeck(JSON.parse(row.payload) as unknown)
  if (!deck) throw new Error("Invalid saved deck")
  return { version: row.version, deck }
}

export function listDecks(db: D1Database, session: Session) {
  return db
    .prepare(
      `
    SELECT version, payload FROM account_decks WHERE account_id = ? AND ${activeSession}
  `,
    )
    .bind(session.id, ...sessionArgs(session))
    .all<DeckRow>()
}

function deckInput(input: unknown): Deck | null {
  const deck = parseDeck(input)
  if (!deck || !ID.test(deck.id) || !Number.isSafeInteger(deck.revision) || !withinDeckLimits(deck))
    return null
  return deck
}

const deckCapacity = "(SELECT count(*) FROM account_decks WHERE account_id = ?) < ?"

async function importDeck(db: D1Database, session: Session, input: unknown): Promise<Response> {
  const deck = deckInput(input)
  if (deck === null) return problem(400)
  const payload = JSON.stringify(deck)
  const fingerprint = await digest(payload)
  const requestId = crypto.randomUUID()
  const version = crypto.randomUUID()
  await db.batch([
    db
      .prepare(
        `
      INSERT INTO account_deck_imports (account_id, fingerprint, request_id, deck_id)
      SELECT ?, ?, ?, CASE WHEN EXISTS (
        SELECT 1 FROM account_decks WHERE account_id = ? AND id = ?
      ) THEN ? ELSE ? END
      WHERE ${activeSession} AND ${deckCapacity}
      ON CONFLICT (account_id, fingerprint) DO NOTHING
    `,
      )
      .bind(
        session.id,
        fingerprint,
        requestId,
        session.id,
        deck.id,
        crypto.randomUUID(),
        deck.id,
        ...sessionArgs(session),
        session.id,
        LIMIT,
      ),
    db
      .prepare(
        `
      INSERT INTO account_decks (account_id, id, version, payload)
      SELECT account_id, deck_id, ?, json_set(?, '$.id', deck_id)
      FROM account_deck_imports WHERE account_id = ? AND fingerprint = ? AND request_id = ?
    `,
      )
      .bind(version, payload, session.id, fingerprint, requestId),
  ])
  const receipt = await db
    .prepare(
      `
    SELECT deck_id AS id FROM account_deck_imports
    WHERE account_id = ? AND fingerprint = ? AND ${activeSession}
  `,
    )
    .bind(session.id, fingerprint, ...sessionArgs(session))
    .first<{ id: string }>()
  return receipt === null ? problem(422) : json(receipt)
}

async function saveDeck(
  db: D1Database,
  session: Session,
  id: string,
  input: Record<string, unknown>,
): Promise<Response> {
  const previous = input["previous"]
  const deck = deckInput(input["deck"])
  if (
    deck?.id !== id ||
    !(previous === null || (typeof previous === "string" && VERSION.test(previous)))
  )
    return problem(400)
  const version = crypto.randomUUID()
  const payload = JSON.stringify(deck)
  const row =
    previous === null
      ? await db
          .prepare(
            `
      INSERT INTO account_decks (account_id, id, version, payload)
      SELECT ?, ?, ?, ? WHERE ${activeSession} AND ${deckCapacity}
      ON CONFLICT (account_id, id) DO NOTHING
      RETURNING version
    `,
          )
          .bind(session.id, id, version, payload, ...sessionArgs(session), session.id, LIMIT)
          .first()
      : await db
          .prepare(
            `
      UPDATE account_decks SET version = ?, payload = ?
      WHERE account_id = ? AND id = ? AND version = ? AND ${activeSession}
      RETURNING version
    `,
          )
          .bind(version, payload, session.id, id, previous, ...sessionArgs(session))
          .first()
  return row === null ? problem(409) : json({ version })
}

function sharedDeckOf(deck: Deck): SharedDeck {
  const { name, edition, format, basis, leader, main, evolve, side } = deck
  return { name, edition, format, basis, leader, main, evolve, side }
}

function randomCode(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(6)), (byte) =>
    ALPHABET.charAt(byte % ALPHABET.length),
  ).join("")
}

async function shareDeck(
  db: D1Database,
  session: Session,
  id: string,
  input: Record<string, unknown>,
): Promise<Response> {
  const version = input["previous"]
  if (typeof version !== "string" || !VERSION.test(version)) return problem(400)
  const existing = () =>
    db
      .prepare(
        `
    SELECT code FROM account_deck_shares
    WHERE account_id = ? AND deck_id = ? AND version = ? AND ${activeSession}
  `,
      )
      .bind(session.id, id, version, ...sessionArgs(session))
      .first<{ code: string }>()
  const alreadyShared = await existing()
  if (alreadyShared !== null) return json(alreadyShared)
  const row = await db
    .prepare(
      `
    SELECT version, payload FROM account_decks
    WHERE account_id = ? AND id = ? AND version = ? AND ${activeSession}
  `,
    )
    .bind(session.id, id, version, ...sessionArgs(session))
    .first<DeckRow>()
  if (row === null) return problem(409)
  const deck = deckOf(row).deck
  if (!withinDeckLimits(deck)) return problem(400)
  const payload = JSON.stringify(sharedDeckOf(deck))
  for (let attempt = 0; attempt < 4; attempt++) {
    const inserted = await db
      .prepare(
        `
      INSERT INTO account_deck_shares (code, account_id, deck_id, version, payload)
      SELECT ?, account_id, id, version, ? FROM account_decks
      WHERE account_id = ? AND id = ? AND version = ? AND ${activeSession}
        AND (SELECT count(*) FROM account_deck_shares WHERE account_id = ?) < ?
      ON CONFLICT DO NOTHING
      RETURNING code
    `,
      )
      .bind(
        randomCode(),
        payload,
        session.id,
        id,
        version,
        ...sessionArgs(session),
        session.id,
        LIMIT,
      )
      .first<{ code: string }>()
    if (inserted !== null) return json(inserted, 201)
    const concurrent = await existing()
    if (concurrent !== null) return json(concurrent)
  }
  return problem(409)
}

export async function readShare(db: D1Database, code: string): Promise<Response> {
  if (!SHORT_CODE.test(code)) return problem(404)
  const row = await db
    .prepare("SELECT payload FROM account_deck_shares WHERE code = ?")
    .bind(code)
    .first<{ payload: string }>()
  return row === null ? problem(404) : json(JSON.parse(row.payload) as unknown)
}

export async function cloudDecks(
  db: D1Database,
  session: Session,
  method: string,
  path: string[],
  body: unknown,
): Promise<Response> {
  const [id, action] = path
  if (path.length === 0 && method === "GET")
    return json((await listDecks(db, session)).results.map(deckOf))
  if (id === "import" && path.length === 1 && method === "POST")
    return importDeck(db, session, body)
  if (id === undefined || !ID.test(id)) return problem(404)
  const input = objectOf(body)
  if (path.length === 2 && action === "share" && method === "POST")
    return shareDeck(db, session, id, input)
  if (path.length === 1 && method === "PUT") return saveDeck(db, session, id, input)
  if (path.length === 1 && method === "DELETE") {
    const version = input["previous"]
    if (typeof version !== "string" || !VERSION.test(version)) return problem(400)
    const row = await db
      .prepare(
        `
      DELETE FROM account_decks WHERE account_id = ? AND id = ? AND version = ? AND ${activeSession}
      RETURNING id
    `,
      )
      .bind(session.id, id, version, ...sessionArgs(session))
      .first()
    return row === null ? problem(409) : json(null)
  }
  return problem(404)
}
