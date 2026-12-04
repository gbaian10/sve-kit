import {
  type Account,
  ACCOUNT_PATH,
  type CloudDeck,
  DECK_SHARE_PATH,
  type Provider,
  SHORT_CODE,
} from "../domain/accounts"
import { readSharedDeck } from "../domain/deck/share"
import type { Deck } from "../domain/deck/types"

export class AccountRequestError extends Error {
  readonly status: number

  constructor(status: number) {
    super(`Account request failed (${String(status)})`)
    this.status = status
  }
}

export interface AccountSession {
  account: Account | null
  providers: Provider[]
}

export async function fetchAccountSession(): Promise<AccountSession | null> {
  const response = await fetch(ACCOUNT_PATH, { signal: AbortSignal.timeout(3500) })
  if (
    response.status === 404 ||
    (response.ok && !response.headers.get("Content-Type")?.includes("application/json"))
  )
    return null
  if (!response.ok) throw new AccountRequestError(response.status)
  return (await response.json()) as AccountSession
}

async function request<T>(
  path: string,
  account: string | null,
  method: string,
  body?: unknown,
): Promise<T> {
  const headers = new Headers()
  if (account !== null) headers.set("X-Sve-Account", account)
  if (body !== undefined) headers.set("Content-Type", "application/json")
  const response = await fetch(path, {
    method,
    headers,
    body: body === undefined ? null : JSON.stringify(body),
    signal: AbortSignal.timeout(10000),
  })
  if (!response.ok) throw new AccountRequestError(response.status)
  return (await response.json()) as T
}

export const accountApi = {
  unlink: (id: string, provider: Provider) =>
    request<null>(`${ACCOUNT_PATH}/identities/${provider}`, id, "DELETE"),
  saveNickname: (id: string, nickname: string) =>
    request<{ nickname: string }>(ACCOUNT_PATH, id, "PATCH", { nickname }),
  logout: (id: string) => request<null>(`${ACCOUNT_PATH}/logout`, id, "POST"),
  delete: (id: string, confirmation: string) =>
    request<null>(ACCOUNT_PATH, id, "DELETE", { confirmation }),
  export: (id: string) => request<unknown>(`${ACCOUNT_PATH}/export`, id, "GET"),
}

const DECKS = `${ACCOUNT_PATH}/decks`
const deckUrl = (id: string) => `${DECKS}/${encodeURIComponent(id)}`

export const cloudDeckApi = {
  list: (id: string) => request<CloudDeck[]>(DECKS, id, "GET"),
  import: (id: string, deck: Deck) => request<{ id: string }>(`${DECKS}/import`, id, "POST", deck),
  save: (id: string, deck: Deck, previous: string | null) =>
    request<{ version: string }>(deckUrl(deck.id), id, "PUT", { deck, previous }),
  remove: (id: string, deckId: string, previous: string) =>
    request<null>(deckUrl(deckId), id, "DELETE", { previous }),
  share: (id: string, deckId: string, previous: string) =>
    request<{ code: string }>(`${deckUrl(deckId)}/share`, id, "POST", { previous }),
  readShare: async (code: string) => {
    if (!SHORT_CODE.test(code)) throw new AccountRequestError(404)
    const result = readSharedDeck(
      await request<unknown>(`${DECK_SHARE_PATH}/${code}`, null, "GET"),
      code,
    )
    if (result === null) throw new AccountRequestError(502)
    return result
  },
}
