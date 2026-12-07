import { useMemo } from "react"

import { prefsStore, usePrefs } from "../../settings"
import { CONDITION_GRADES, conditionGrade } from "./calc"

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
  const conditions = new Set(
    (strings(raw["conditions"]) ?? DECK_PRICE_DEFAULTS.conditions).map(conditionGrade),
  )
  return {
    conditions: CONDITION_GRADES.filter((grade) => conditions.has(grade)),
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

/** Cards the reader set aside for one deck code: excluded ones stay listed, removed ones do not. */
export interface DeckEdits {
  readonly excluded: readonly string[]
  readonly removed: readonly string[]
}

const EDITS_KEY = "deckPriceEdits"
const NO_EDITS: DeckEdits = { excluded: [], removed: [] }
const KEPT_DECKS = 30

function readEdits(value: unknown): Record<string, DeckEdits> {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return {}
  const result = new Map<string, DeckEdits>()
  for (const [code, entry] of Object.entries(value)) {
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) continue
    const raw = entry as Record<string, unknown>
    result.set(code, {
      excluded: strings(raw["excluded"]) ?? [],
      removed: strings(raw["removed"]) ?? [],
    })
  }
  return Object.fromEntries(result)
}

export function useDeckEdits(code: string): DeckEdits {
  const saved = usePrefs().extensions[EDITS_KEY]
  return useMemo(() => {
    const all = readEdits(saved)
    return Object.hasOwn(all, code) ? (all[code] ?? NO_EDITS) : NO_EDITS
  }, [saved, code])
}

export function setDeckEdits(code: string, edits: DeckEdits) {
  const { extensions } = prefsStore.get()
  const next = new Map(Object.entries(readEdits(extensions[EDITS_KEY])))
  next.delete(code)
  if (edits.excluded.length > 0 || edits.removed.length > 0) next.set(code, edits)
  prefsStore.set({
    extensions: {
      ...extensions,
      [EDITS_KEY]: Object.fromEntries([...next].slice(-KEPT_DECKS)),
    },
  })
}
