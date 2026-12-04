import { describe, expect, it } from "vitest"

import type { SharedDeck } from "../accounts"
import { cloudCopyName, readSharedDeck, withinDeckLimits } from "./share"

const cardId = `c:${"1".repeat(32)}`
const printingId = `p:${"2".repeat(32)}`
const row = { cardId, printingId, count: 1 }
const deck: SharedDeck = {
  name: "Test deck",
  edition: "jp",
  format: "standard",
  basis: { kind: "class", classCode: "royal" },
  leader: { cardId, printingId },
  main: [row],
  evolve: [],
  side: [],
}

describe("cloud deck limits", () => {
  it("counts Unicode code points and rejects blank names", () => {
    expect(withinDeckLimits({ ...deck, name: "🃏".repeat(50) })).toBe(true)
    expect(withinDeckLimits({ ...deck, name: "🃏".repeat(51) })).toBe(false)
    expect(withinDeckLimits({ ...deck, name: "　 " })).toBe(false)
  })

  it("keeps the full copy suffix when duplicating a deck with a maximum-length name", () => {
    expect(cloudCopyName("🃏".repeat(50), " (copy)")).toBe(`${"🃏".repeat(43)} (copy)`)
  })

  it.each(["\n", "\u007f", "\u202e", "\u200d", "\ufeff", "\ufe0f"])(
    "rejects an invisible character in the name (%j)",
    (character) => {
      expect(withinDeckLimits({ ...deck, name: `${character}Deck` })).toBe(false)
    },
  )

  it.each(["main", "evolve", "side"] as const)("limits rows and copies in %s", (section) => {
    const rows = Array.from({ length: 120 }, () => ({ ...row, count: 60 }))
    expect(withinDeckLimits({ ...deck, [section]: rows })).toBe(true)
    expect(withinDeckLimits({ ...deck, [section]: [...rows, row] })).toBe(false)
    expect(withinDeckLimits({ ...deck, [section]: [{ ...row, count: 61 }] })).toBe(false)
  })

  it("requires registry IDs for cards and printings, including the leader", () => {
    expect(withinDeckLimits(deck)).toBe(true)
    expect(withinDeckLimits({ ...deck, main: [{ ...row, cardId: `${cardId}1` }] })).toBe(false)
    expect(withinDeckLimits({ ...deck, main: [{ ...row, cardId: printingId }] })).toBe(false)
    expect(withinDeckLimits({ ...deck, leader: { cardId, printingId: `${printingId}2` } })).toBe(
      false,
    )
    expect(withinDeckLimits({ ...deck, leader: { cardId, printingId: cardId } })).toBe(false)
  })

  it("bounds class and title codes and checks their alphabet", () => {
    expect(withinDeckLimits({ ...deck, basis: { kind: "class", classCode: "a".repeat(32) } })).toBe(
      true,
    )
    expect(withinDeckLimits({ ...deck, basis: { kind: "class", classCode: "a".repeat(33) } })).toBe(
      false,
    )
    expect(withinDeckLimits({ ...deck, basis: { kind: "title", titleCode: "a".repeat(32) } })).toBe(
      true,
    )
    expect(withinDeckLimits({ ...deck, basis: { kind: "title", titleCode: "a".repeat(33) } })).toBe(
      false,
    )
    expect(withinDeckLimits({ ...deck, basis: { kind: "title", titleCode: "sample title" } })).toBe(
      false,
    )
    expect(withinDeckLimits({ ...deck, basis: { kind: "title", titleCode: "sample.title" } })).toBe(
      false,
    )
  })
})

describe("reading a shared deck", () => {
  it("preserves valid shares and rejects an invalid shape", () => {
    expect(readSharedDeck(deck, "ABC234")).toEqual({ deck, adjusted: false })
    expect(readSharedDeck({ ...deck, main: "missing" }, "ABC234")).toBeNull()
  })

  it("bounds an existing oversized share without discarding its valid cards", () => {
    const legacy = {
      ...deck,
      name: `\u202e${"🃏".repeat(51)}`,
      main: Array.from({ length: 121 }, () => ({ ...row, count: 61 })),
      evolve: [{ ...row, cardId: "not a registry ID" }],
      side: [{ ...row, printingId: "not a printing ID" }],
    }
    expect(readSharedDeck(legacy, "ABC234")).toEqual({
      adjusted: true,
      deck: {
        ...deck,
        name: "🃏".repeat(50),
        main: Array.from({ length: 120 }, () => ({ ...row, count: 60 })),
        evolve: [],
        side: [{ cardId, count: 1 }],
      },
    })
  })
})
