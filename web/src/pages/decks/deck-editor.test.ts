import { describe, expect, it } from "vitest"

import type { ConstructionIndex, IndexCard } from "../../domain/deck/construction"
import { createDeck } from "../../domain/deck/model"
import { deckProblems } from "../../domain/deck/rules"
import type { Deck } from "../../domain/deck/types"
import { card, lookup } from "../../test-utils/deck-cards"
import { createDeckEditor } from "./deck-editor"
import type { DeckFacts } from "./deck-info"

const cards = lookup(
  card("c:follower"),
  card("c:evolved", { specialKinds: ["evolve"] }),
  card("c:leader", { typeCode: "leader" }),
  card("c:token", { specialKinds: ["token"] }),
  card("c:alternate"),
  card("c:text-limit"),
  card("c:dragon", { classCode: "dragon" }),
)
// The editor only asks the facts for each card's rule facts.
const facts = { factsOf: cards } as unknown as DeckFacts

const indexed = (name: number, zone: IndexCard["zone"] = "main"): IndexCard => ({
  name,
  zone,
  classCode: "forest",
  titles: [],
  startAmulet: false,
})
const byId = new Map([
  ["c:follower", indexed(1)],
  ["c:alternate", indexed(1)],
  ["c:evolved", indexed(1, "evolve")],
  ["c:leader", indexed(2, "leader")],
  ["c:token", { ...indexed(3, "none"), classCode: null }],
  ["c:text-limit", { ...indexed(4), copies: { main: 6 } }],
  ["c:dragon", { ...indexed(5), classCode: "dragon" }],
])
const index: ConstructionIndex = {
  card: (cardId) => byId.get(cardId),
  titleRules: new Map(),
  formats: new Map([["standard", { coverage: [["2026-01-01", null]], restrictions: [] }]]),
}
const checkDate = "2026-11-03"

const base = createDeck(
  { name: "編輯", edition: "jp", basis: { kind: "class", classCode: "forest" } },
  new Date("2026-11-03T00:00:00.000Z"),
)

/** An editor over `deck`; returns the decks it saved. */
function editorOf(deck: Partial<Deck> = {}, withFacts: DeckFacts | null = facts) {
  const saved: Deck[] = []
  const working = { ...base, ...deck }
  const editor = createDeckEditor(
    {
      deck: working,
      facts: withFacts,
      printingsReady: true,
      dataFailed: false,
      retryData: () => undefined,
      restrictions: new Map(),
      construction: withFacts ? { state: "ready", index } : { state: "loading" },
      problems: deckProblems(working, index, checkDate, (id) => cards(id)?.name),
      uiLanguage: "zh-TW",
      textLang: "ja",
      nameDisplay: "original",
      describeProblem: (problem) => (typeof problem === "string" ? problem : problem.kind),
      openCard: () => undefined,
      highlight: null,
      focusCard: () => undefined,
      pickLeader: () => undefined,
    },
    checkDate,
    (next) => saved.push(next),
  )
  return { editor, saved }
}

describe("deck editor", () => {
  it("adds a card where it belongs, a leader as the leader, and nothing it cannot place", () => {
    const { editor, saved } = editorOf()
    editor.add("c:follower")
    editor.add("c:evolved", "p:evolved-alt")
    editor.add("c:leader", "p:leader-alt")
    editor.add("c:token")
    editor.add("c:unknown")
    expect(saved.map((deck) => [deck.main, deck.evolve, deck.leader])).toEqual([
      [[{ cardId: "c:follower", count: 1 }], [], null],
      [[], [{ cardId: "c:evolved", count: 1, printingId: "p:evolved-alt" }], null],
      [[], [], { cardId: "c:leader", printingId: "p:leader-alt" }],
    ])
  })

  it("blocks a fourth copy across card IDs, while removing copies and adding to side remain available", () => {
    const { editor, saved } = editorOf({ main: [{ cardId: "c:follower", count: 3 }] })
    expect(editor.statusOf("c:follower")).toMatchObject({ placement: "main", count: 3, limit: 3 })
    editor.add("c:follower")
    editor.add("c:alternate")
    expect(saved).toHaveLength(0)
    expect(editor.addBlock("c:alternate")).toMatchObject({ kind: "sameNameOver" })
    editor.addToSide("c:alternate", "p:alternate-special")
    expect(saved[0]?.side).toEqual([
      { cardId: "c:alternate", count: 1, printingId: "p:alternate-special" },
    ])
    editor.remove("c:evolved")
    editor.remove("c:leader")
    expect(saved).toHaveLength(1)
    editor.remove("c:follower")
    expect(saved[1]?.main).toEqual([{ cardId: "c:follower", count: 2 }])
  })

  it("does not let violations already in an imported deck block a legal card", () => {
    const { editor, saved } = editorOf({
      main: [
        { cardId: "c:dragon", count: 1 },
        { cardId: "c:follower", count: 4 },
        { cardId: "c:text-limit", count: 1 },
      ],
    })
    expect(editor.addBlock("c:text-limit")).toBeUndefined()
    expect(editor.addBlock("c:dragon")).toMatchObject({ kind: "classMismatch" })
    expect(editor.addBlock("c:follower")).toMatchObject({ kind: "sameNameOver" })
    editor.add("c:text-limit")
    expect(saved[0]?.main).toContainEqual({ cardId: "c:text-limit", count: 2 })
  })

  it("honors card text and rejects additions to the wrong section", () => {
    const { editor, saved } = editorOf({ main: [{ cardId: "c:text-limit", count: 5 }] })
    editor.setCount("main", "c:text-limit", 7)
    editor.setCount("main", "c:evolved", 1)
    editor.setCount("evolve", "c:follower", 1)
    editor.setCount("main", "c:leader", 1)
    editor.setCount("main", "c:token", 1)
    editor.setCount("main", "c:dragon", 1)
    expect(saved).toHaveLength(0)
    editor.add("c:text-limit")
    expect(saved[0]?.main).toEqual([{ cardId: "c:text-limit", count: 6 }])
  })

  it("knows nothing about cards before the facts load", () => {
    const { editor, saved } = editorOf({ leader: { cardId: "c:leader" } }, null)
    expect(editor.statusOf("c:leader")).toEqual({
      placement: "none",
      count: 0,
      sideCount: 0,
      limit: 0,
      isLeader: true,
    })
    editor.add("c:follower")
    expect(saved).toEqual([])
  })

  it("sets counts, printings and the name, and clears the leader", () => {
    const { editor, saved } = editorOf({
      leader: { cardId: "c:leader" },
      main: [{ cardId: "c:follower", count: 1 }],
    })
    editor.setCount("main", "c:follower", 2)
    editor.setPrinting("main", "c:follower", "p:follower-alt")
    editor.setPrinting("leader", "c:leader", "p:leader-alt")
    // Another card's printing cannot become the leader's.
    editor.setPrinting("leader", "c:follower", "p:follower-alt")
    editor.rename("新名")
    editor.setLeader(null)
    expect(saved.map((deck) => [deck.main, deck.leader, deck.name])).toEqual([
      [[{ cardId: "c:follower", count: 2 }], { cardId: "c:leader" }, "編輯"],
      [
        [{ cardId: "c:follower", count: 1, printingId: "p:follower-alt" }],
        { cardId: "c:leader" },
        "編輯",
      ],
      [
        [{ cardId: "c:follower", count: 1 }],
        { cardId: "c:leader", printingId: "p:leader-alt" },
        "編輯",
      ],
      [[{ cardId: "c:follower", count: 1 }], { cardId: "c:leader" }, "新名"],
      [[{ cardId: "c:follower", count: 1 }], null, "編輯"],
    ])
  })

  it("moves side cards into their deck, but not ones that are absent or belong nowhere", () => {
    const { editor, saved } = editorOf({
      main: [{ cardId: "c:follower", count: 1 }],
      side: [
        { cardId: "c:follower", count: 2 },
        { cardId: "c:token", count: 1 },
      ],
    })
    expect(editor.statusOf("c:follower").sideCount).toBe(2)
    editor.moveIn("c:evolved")
    editor.moveIn("c:token")
    editor.moveIn("c:follower")
    expect(saved).toHaveLength(1)
    expect(saved[0]?.main).toEqual([{ cardId: "c:follower", count: 3 }])
    expect(saved[0]?.side).toEqual([{ cardId: "c:token", count: 1 }])
  })

  it("keeps all copies in the maybeboard when moving them back would exceed the limit", () => {
    const { editor, saved } = editorOf({
      main: [{ cardId: "c:follower", count: 2 }],
      side: [{ cardId: "c:alternate", count: 2 }],
    })
    expect(editor.moveInBlock("c:alternate")).toMatchObject({ kind: "sameNameOver" })
    editor.moveIn("c:alternate")
    expect(saved).toHaveLength(0)
  })

  it("moves an imported wrong-zone card out with its printing and returns it to the correct section", () => {
    const { editor, saved } = editorOf({
      main: [{ cardId: "c:evolved", count: 2, printingId: "p:evolved-alt" }],
    })
    expect(editor.entryProblem("main", "c:evolved")).toMatchObject({ kind: "mainWrongCard" })
    editor.moveToSide("main", "c:evolved")
    expect(saved[0]?.main).toEqual([])
    const restored = editorOf(saved[0])
    restored.editor.moveIn("c:evolved")
    expect(restored.saved[0]?.evolve).toEqual([
      { cardId: "c:evolved", count: 2, printingId: "p:evolved-alt" },
    ])
    expect(restored.saved[0]?.side).toEqual([])
  })

  it("moves nothing in before the facts load", () => {
    const { editor, saved } = editorOf({ side: [{ cardId: "c:follower", count: 1 }] }, null)
    editor.moveIn("c:follower")
    expect(saved).toEqual([])
  })

  it("keeps spare copies of the selected leader in the maybeboard", () => {
    const { editor, saved } = editorOf({ side: [{ cardId: "c:leader", count: 2 }] })
    editor.moveIn("c:leader")
    expect(saved[0]?.leader).toEqual({ cardId: "c:leader" })
    expect(saved[0]?.side).toEqual([{ cardId: "c:leader", count: 1 }])
    const selected = editorOf(saved[0])
    expect(selected.editor.moveInBlock("c:leader")).toBe("leaderAlreadySet")
    selected.editor.moveIn("c:leader")
    expect(selected.saved).toEqual([])
  })
})
