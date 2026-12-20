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
  nickname: string
  identities: Identity[]
}

export const ACCOUNT_DELETE_CONFIRMATION = "DELETE"

export function normalizedNickname(value: unknown): string | null {
  if (typeof value !== "string" || /[\p{Cc}\p{Bidi_Control}\u200b\u200c\u2060\ufeff]/u.test(value))
    return null
  // Keep ZWJ only where it participates in a recognized emoji sequence.
  if (value.replaceAll(/\p{RGI_Emoji_ZWJ_Sequence}/gv, "").includes("\u200d")) return null
  const nickname = value.trim()
  return /^.{1,32}$/su.test(nickname) ? nickname : null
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
