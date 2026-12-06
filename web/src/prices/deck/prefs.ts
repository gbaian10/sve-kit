import { useMemo } from "react"

import { prefsStore, usePrefs } from "../../settings"

export type MaxShops = "1" | "2" | "3" | "4"
export type DetailImages = "none" | "small" | "large"

/**
 * What the reader accepts and how the total is reckoned, kept on this device. Conditions are
 * stored as accepted (a new grade in the data stays out until chosen); rarities and shops as
 * excluded (a new one is accepted until turned off).
 */
export interface DeckPricePrefs {
  readonly conditions: readonly string[]
  readonly excludedRarities: readonly string[]
  readonly excludedShops: readonly string[]
  readonly outsideRarity: "missing" | "replace"
  /** Shipping in yen per shop id; a shop without one costs nothing to ship from. */
  readonly shipping: Readonly<Record<string, number>>
  readonly mode: "cheapest" | "chosen"
  readonly maxShops: MaxShops
  readonly images: DetailImages
}

const KEY = "deckPrices"
const DECK_PRICE_DEFAULTS: DeckPricePrefs = {
  conditions: ["a", "a-"],
  excludedRarities: [],
  excludedShops: [],
  outsideRarity: "missing",
  shipping: {},
  mode: "cheapest",
  maxShops: "2",
  images: "small",
}

const strings = (value: unknown): string[] | undefined =>
  Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : undefined

function fees(value: unknown): Record<string, number> {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return {}
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, number] =>
        typeof entry[1] === "number" && Number.isSafeInteger(entry[1]) && entry[1] > 0,
    ),
  )
}

function readPrefs(value: unknown): DeckPricePrefs {
  if (value === null || typeof value !== "object" || Array.isArray(value))
    return DECK_PRICE_DEFAULTS
  const raw = value as Record<string, unknown>
  const maxShops = raw["maxShops"]
  const images = raw["images"]
  return {
    conditions: strings(raw["conditions"]) ?? DECK_PRICE_DEFAULTS.conditions,
    excludedRarities: strings(raw["excludedRarities"]) ?? [],
    excludedShops: strings(raw["excludedShops"]) ?? [],
    outsideRarity: raw["outsideRarity"] === "replace" ? "replace" : "missing",
    shipping: fees(raw["shipping"]),
    mode: raw["mode"] === "chosen" ? "chosen" : "cheapest",
    maxShops:
      maxShops === "1" || maxShops === "2" || maxShops === "3" || maxShops === "4"
        ? maxShops
        : DECK_PRICE_DEFAULTS.maxShops,
    images: images === "none" || images === "large" ? images : "small",
  }
}

export function useDeckPricePrefs(): DeckPricePrefs {
  const saved = usePrefs().extensions[KEY]
  return useMemo(() => readPrefs(saved), [saved])
}

export function setDeckPricePrefs(patch: Partial<DeckPricePrefs>) {
  const { extensions } = prefsStore.get()
  prefsStore.set({
    extensions: { ...extensions, [KEY]: { ...readPrefs(extensions[KEY]), ...patch } },
  })
}

/** Back to the defaults for what is accepted; shipping and the display stay as entered. */
export function resetDeckPriceFilters() {
  const current = readPrefs(prefsStore.get().extensions[KEY])
  setDeckPricePrefs({
    ...DECK_PRICE_DEFAULTS,
    shipping: current.shipping,
    images: current.images,
  })
}
