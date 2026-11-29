import type { Deck } from "./deck/types"

export const PROVIDERS = ["google", "discord"] as const
export type Provider = (typeof PROVIDERS)[number]

export function providerOf(value: string | undefined): Provider | undefined {
  return PROVIDERS.find((provider) => provider === value)
}

export interface Identity {
  provider: Provider
  name: string
  email: string | null
}

export interface Account {
  id: string
  identities: Identity[]
}

export interface CloudDeck {
  deck: Deck
  version: string
}

export type SharedDeck = Pick<
  Deck,
  "name" | "edition" | "format" | "basis" | "leader" | "main" | "evolve" | "side"
>

export const ACCOUNT_PATH = "/api/account"
export const AUTH_PATH = "/api/auth"
export const DECK_SHARE_PATH = "/api/deck-shares"
export const SHORT_CODE = /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{6}$/
