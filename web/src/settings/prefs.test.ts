import { afterEach, describe, expect, it, vi } from "vitest"

import { DEFAULT_PREFS, PREFS_KEY, showsOtherEdition } from "./prefs"
import { readPrefs, writePrefs } from "./prefs-read-write"
import { createPrefsStore } from "./prefs-storage"

afterEach(() => {
  vi.restoreAllMocks()
  localStorage.clear()
})

function blocked(): never {
  throw new DOMException("blocked", "SecurityError")
}

function stored(): unknown {
  const raw = localStorage.getItem(PREFS_KEY)
  return raw === null ? null : JSON.parse(raw)
}

describe("readPrefs", () => {
  it("returns the defaults when nothing is stored", () => {
    expect(readPrefs()).toEqual(DEFAULT_PREFS)
    expect(DEFAULT_PREFS).toMatchObject({
      uiLanguage: null,
      cardEdition: "jp",
      nameDisplay: "both",
      effectLanguage: "both",
      symbolLabels: false,
      flavorDisplay: "both",
      qaDisplay: "both",
      theme: "system",
      accent: null,
      gridDensity: 2,
      viewMode: "grid",
      cardsLayout: "cardLeft",
    })
  })

  it("ignores the retired ban-region key stored by older versions", () => {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, banRegion: "en", cardEdition: "en" }))
    const prefs = readPrefs()
    expect(prefs.cardEdition).toBe("en")
    expect("banRegion" in prefs).toBe(false)
  })

  it("defaults older settings to the small recogniser and restores a saved large selection", () => {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, cardEdition: "en" }))
    expect(readPrefs()).toMatchObject({ scanRecognizer: "rec-small", cardEdition: "en" })
    writePrefs({ ...readPrefs(), scanRecognizer: "rec" })
    expect(readPrefs()).toMatchObject({ scanRecognizer: "rec", cardEdition: "en" })
  })

  it("carries the old effect, flavor and Q&A choices over once", () => {
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({ v: 1, effectLanguage: "original", showFlavorText: false }),
    )
    expect(readPrefs()).toMatchObject({
      effectLanguage: "original",
      flavorDisplay: "none",
      qaDisplay: "original",
    })
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({ v: 1, effectLanguage: "translated", showFlavorText: true }),
    )
    expect(readPrefs()).toMatchObject({ flavorDisplay: "translated", qaDisplay: "translated" })
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({
        v: 1,
        effectLanguage: "original",
        flavorDisplay: "both",
        qaDisplay: "none",
      }),
    )
    expect(readPrefs()).toMatchObject({ flavorDisplay: "both", qaDisplay: "none" })
    // The effect text cannot be hidden, so a stored "none" is not a choice.
    localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, effectLanguage: "none" }))
    expect(readPrefs().effectLanguage).toBe(DEFAULT_PREFS.effectLanguage)
  })

  it("round-trips a full object", () => {
    expect(writePrefs({ ...DEFAULT_PREFS, theme: "dark", accent: "red", gridDensity: 3 })).toBe(
      true,
    )
    expect(readPrefs()).toEqual({ ...DEFAULT_PREFS, theme: "dark", accent: "red", gridDensity: 3 })
    expect(stored()).toMatchObject({ v: 1, theme: "dark" })
  })

  it("falls back per field when a stored value is invalid", () => {
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({
        v: 1,
        uiLanguage: "zh-CN",
        cardEdition: "kr",
        theme: "dark",
        accent: "cyan",
        gridDensity: 5,
        viewMode: "table",
        symbolLabels: "yes",
        cardsLayout: "sideways",
      }),
    )
    expect(readPrefs()).toEqual({ ...DEFAULT_PREFS, theme: "dark", viewMode: "table" })
  })

  it("keeps a stored layout choice", () => {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, cardsLayout: "filterLeft" }))
    expect(readPrefs().cardsLayout).toBe("filterLeft")
  })

  it("ignores the removed data-saver field without touching the rest", () => {
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({ v: 1, dataSaver: true, termEmphasis: false, theme: "dark" }),
    )
    const prefs = readPrefs()
    expect(prefs).toEqual({ ...DEFAULT_PREFS, termEmphasis: false, theme: "dark" })
    expect(prefs).not.toHaveProperty("dataSaver")
  })

  it.each([
    JSON.stringify({ theme: "dark" }),
    JSON.stringify({ v: 2, theme: "dark" }),
    JSON.stringify({ v: "1", theme: "dark" }),
    JSON.stringify({ v: null, theme: "dark" }),
  ])("treats a missing or different version as another build's data: %s", (raw) => {
    localStorage.setItem(PREFS_KEY, raw)
    expect(readPrefs()).toEqual(DEFAULT_PREFS)
  })

  it.each(["not json", "[]", "null", "42", '"dark"'])(
    "ignores unusable storage content %s",
    (raw) => {
      localStorage.setItem(PREFS_KEY, raw)
      expect(readPrefs()).toEqual(DEFAULT_PREFS)
    },
  )

  it("survives storage that throws", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(blocked)
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(blocked)
    expect(readPrefs()).toEqual(DEFAULT_PREFS)
    expect(writePrefs(DEFAULT_PREFS)).toBe(false)
  })

  it("survives a localStorage getter that throws", () => {
    const descriptor = Object.getOwnPropertyDescriptor(window, "localStorage")
    Object.defineProperty(window, "localStorage", { configurable: true, get: blocked })
    try {
      expect(readPrefs()).toEqual(DEFAULT_PREFS)
      expect(writePrefs(DEFAULT_PREFS)).toBe(false)
    } finally {
      if (descriptor) Object.defineProperty(window, "localStorage", descriptor)
    }
  })
})

describe("createPrefsStore", () => {
  it("reads once, updates by patch, persists and notifies", () => {
    const store = createPrefsStore()
    const listener = vi.fn()
    const unsubscribe = store.subscribe(listener)

    expect(store.get()).toEqual(DEFAULT_PREFS)
    expect(store.set({ theme: "light", accent: "amber" })).toBe(true)
    expect(listener).toHaveBeenCalledTimes(1)
    expect(store.get()).toMatchObject({ theme: "light", accent: "amber" })
    expect(stored()).toMatchObject({ theme: "light", accent: "amber" })

    unsubscribe()
    store.set({ symbolLabels: true })
    expect(listener).toHaveBeenCalledTimes(1)
  })

  it("returns the same snapshot object until something changes", () => {
    const store = createPrefsStore()
    const first = store.get()
    expect(store.get()).toBe(first)
    store.set({ viewMode: "list" })
    expect(store.get()).not.toBe(first)
  })

  it("reload re-reads storage and notifies", () => {
    const store = createPrefsStore()
    const listener = vi.fn()
    store.subscribe(listener)
    writePrefs({ ...DEFAULT_PREFS, viewMode: "table" })
    expect(store.get().viewMode).toBe("grid")
    store.reload()
    expect(store.get().viewMode).toBe("table")
    expect(listener).toHaveBeenCalledTimes(1)
  })

  it("keeps the in-memory value even when persisting fails", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(blocked)
    const store = createPrefsStore()
    expect(store.set({ gridDensity: 3 })).toBe(false)
    expect(store.get().gridDensity).toBe(3)
  })

  it("uses an explicitly passed storage", () => {
    const backing = new Map<string, string>()
    const storage = {
      getItem: (key: string) => backing.get(key) ?? null,
      setItem: (key: string, value: string) => {
        backing.set(key, value)
      },
    } as unknown as Storage
    const store = createPrefsStore(() => storage)
    store.set({ cardEdition: "en" })
    expect(backing.has(PREFS_KEY)).toBe(true)
    expect(localStorage.getItem(PREFS_KEY)).toBeNull()
    expect(createPrefsStore(() => storage).get().cardEdition).toBe("en")
  })
})

it.each([undefined, null, true, { jp: true }])(
  "uses the edition defaults without a complete comparison choice (%s)",
  (value) => {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, showOtherEdition: value }))
    expect(showsOtherEdition(readPrefs(), "jp")).toBe(false)
    expect(showsOtherEdition(readPrefs(), "en")).toBe(true)
  },
)

it("restores each edition's comparison choice independently", () => {
  localStorage.setItem(
    PREFS_KEY,
    JSON.stringify({ v: 1, showOtherEdition: { jp: true, en: false } }),
  )
  const prefs = readPrefs()
  expect(showsOtherEdition(prefs, "jp")).toBe(true)
  expect(showsOtherEdition(prefs, "en")).toBe(false)
  writePrefs(prefs)
  expect(readPrefs().showOtherEdition).toEqual({ jp: true, en: false })
})

it("persists list columns and widths, rejecting settings without an identity column", () => {
  const store = createPrefsStore()
  store.set({
    listWidths: { name: 280 },
    listMobileWidths: { number: 160 },
    listVisibility: { ...DEFAULT_PREFS.listVisibility, rarity: false },
  })
  expect(createPrefsStore().get()).toMatchObject({
    listWidths: { name: 280 },
    listMobileWidths: { number: 160 },
    listVisibility: { rarity: false },
  })
  localStorage.setItem(
    PREFS_KEY,
    JSON.stringify({
      v: 1,
      listVisibility: { ...DEFAULT_PREFS.listVisibility, number: false, name: false },
    }),
  )
  expect(readPrefs().listVisibility).toEqual(DEFAULT_PREFS.listVisibility)
})

it("preserves eight-column preferences while inserting new columns after rarity", () => {
  const listOrder = ["number", "name", "rarity", "class", "cost", "attack", "defense", "effect"]
  const listVisibility = Object.fromEntries(
    listOrder.map((column) => [column, column !== "rarity"]),
  )
  localStorage.setItem(PREFS_KEY, JSON.stringify({ v: 1, listOrder, listVisibility }))
  const prefs = readPrefs()
  expect(prefs.listOrder).toEqual(DEFAULT_PREFS.listOrder)
  expect(prefs.listVisibility).toEqual({ ...DEFAULT_PREFS.listVisibility, rarity: false })
})

it("cleans a saved column order and fills missing columns after default predecessors", () => {
  localStorage.setItem(
    PREFS_KEY,
    JSON.stringify({ v: 1, listOrder: ["effect", "name", "removed", "effect"] }),
  )
  expect(readPrefs().listOrder).toEqual([
    "number",
    "effect",
    "name",
    "rarity",
    "location",
    "type",
    "class",
    "cost",
    "attack",
    "defense",
  ])
  const store = createPrefsStore()
  store.set({ listOrder: readPrefs().listOrder })
  expect(createPrefsStore().get().listOrder).toEqual(store.get().listOrder)
  store.set(DEFAULT_PREFS)
  expect(createPrefsStore().get().listOrder).toEqual(DEFAULT_PREFS.listOrder)
})
