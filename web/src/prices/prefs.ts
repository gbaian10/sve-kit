import { prefsStore, usePrefs } from "../settings"

export type PricePosition = "afterLinks" | "above"

interface PricePrefs {
  readonly enabled: boolean
  readonly hiddenShops: readonly string[]
  readonly position: PricePosition
}

const KEY = "cardPrices"
const DEFAULTS: PricePrefs = { enabled: true, hiddenShops: [], position: "afterLinks" }

function readPrefs(value: unknown): PricePrefs {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return DEFAULTS
  const raw = value as Record<string, unknown>
  const hidden = raw["hiddenShops"]
  return {
    enabled: raw["enabled"] !== false,
    hiddenShops: Array.isArray(hidden)
      ? hidden.filter((id): id is string => typeof id === "string")
      : [],
    position: raw["position"] === "above" ? "above" : DEFAULTS.position,
  }
}

export function usePricePrefs(): PricePrefs {
  return readPrefs(usePrefs().extensions[KEY])
}

export function setPricePrefs(patch: Partial<PricePrefs>) {
  const { extensions } = prefsStore.get()
  prefsStore.set({
    extensions: { ...extensions, [KEY]: { ...readPrefs(extensions[KEY]), ...patch } },
  })
}

export function resetPricePrefs() {
  const { extensions } = prefsStore.get()
  const { [KEY]: _price, ...next } = extensions
  prefsStore.set({ extensions: next })
}
