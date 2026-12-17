import { createContext, useContext } from "react"

import type { CardRestriction, CardSummary } from "../../data"
import { copyLimit } from "../../domain/copyLimit"
import { SAME_NAME_LIMIT, sameNameCopyLimit } from "../../domain/deck/construction"
import {
  countOf,
  editDeck,
  type Placement,
  placementOf,
  withCount,
  withPrinting,
} from "../../domain/deck/model"
import { type DeckProblem, deckProblems } from "../../domain/deck/rules"
import type { Deck, DeckSection } from "../../domain/deck/types"
import type { NameDisplay } from "../../domain/nameDisplay"
import type { TextLang } from "../../domain/search"
import type { UiLanguage } from "../../i18n"
import type { DeckFacts } from "./deck-info"
import type { ConstructionState } from "./useDeckData"

interface CardStatus {
  readonly placement: Placement
  /** Copies in the card's own deck (main or evolve). */
  readonly count: number
  readonly sideCount: number
  /** The copy limit the stepper shows for this card. */
  readonly limit: number
  readonly sameNameCount?: number | undefined
  readonly isLeader: boolean
}

type DeckSlot = Exclude<DeckSection, "side"> | "leader"
type DeckPatch = Partial<Pick<Deck, DeckSection | "leader" | "name">>
export type AdditionBlock =
  DeckProblem | "rulesLoading" | "rulesFailed" | "notAllowedHint" | "leaderAlreadySet"
type Addition = { readonly patch: DeckPatch } | { readonly block: AdditionBlock }

const ADDITION_ERRORS = new Set<DeckProblem["kind"]>([
  "leaderNotLeader",
  "leaderClassMismatch",
  "leaderTitleMismatch",
  "mainWrongCard",
  "evolveWrongCard",
  "classMismatch",
  "titleMismatch",
  "triggerClassMismatch",
  "sameNameOver",
  "unknownCard",
])

function appliesToSlot(problem: DeckProblem, slot: DeckSlot): boolean {
  switch (problem.kind) {
    case "mainWrongCard":
      return slot === "main"
    case "evolveWrongCard":
      return slot === "evolve"
    case "sameNameOver":
      return problem.values["section"] === slot
    case "leaderNotLeader":
    case "leaderClassMismatch":
    case "leaderTitleMismatch":
      return slot === "leader"
    case "classMismatch":
    case "titleMismatch":
    case "triggerClassMismatch":
      return slot !== "leader"
    default:
      return true
  }
}

export interface DeckEditor {
  readonly deck: Deck
  readonly facts: DeckFacts | null
  /** All printings of the edition are known (see `useDeckData`). */
  readonly printingsReady: boolean
  /** The cards or their printings could not be loaded; `retryData` asks again. */
  readonly dataFailed: boolean
  readonly retryData: () => void
  readonly restrictions: ReadonlyMap<string, readonly CardRestriction[]>
  readonly construction: ConstructionState
  readonly problems: readonly DeckProblem[]
  readonly uiLanguage: UiLanguage
  readonly textLang: TextLang
  readonly nameDisplay: NameDisplay
  readonly describeProblem: (problem: AdditionBlock, prospective?: boolean) => string
  readonly statusOf: (cardId: string) => CardStatus
  readonly addBlock: (
    cardId: string,
    printingId?: string,
    slot?: DeckSlot,
  ) => AdditionBlock | undefined
  readonly addToSide: (cardId: string, printingId?: string) => void
  /** One more copy where the card belongs; a leader becomes the deck's leader. */
  readonly add: (cardId: string, printingId?: string) => void
  /** One copy fewer from the card's own deck. */
  readonly remove: (cardId: string) => void
  readonly setCount: (section: DeckSection, cardId: string, count: number) => void
  readonly setLeader: (cardId: string | null, printingId?: string) => void
  readonly setPrinting: (
    section: DeckSection | "leader",
    cardId: string,
    printingId: string | undefined,
  ) => void
  readonly moveInBlock: (cardId: string) => AdditionBlock | undefined
  /** Moves a card from the side list back into the deck it belongs to. */
  readonly moveIn: (cardId: string) => void
  readonly entryProblem: (slot: DeckSlot, cardId: string) => DeckProblem | undefined
  readonly moveToSide: (slot: DeckSlot, cardId: string) => void
  readonly rename: (name: string) => void
  /** Opens the card over the pool. */
  readonly openCard: (summary: CardSummary) => void
  /** The card the deck list scrolls to and outlines (a problem was clicked). */
  readonly highlight: string | null
  readonly focusCard: (cardId: string) => void
  /** Shows leaders in the pool so one can be picked. */
  readonly pickLeader: () => void
}

export const DeckEditorContext = createContext<DeckEditor | null>(null)

export function useDeckEditor(): DeckEditor {
  const editor = useContext(DeckEditorContext)
  if (!editor) throw new Error("useDeckEditor needs a DeckEditorContext")
  return editor
}

type EditorView = Pick<
  DeckEditor,
  | "deck"
  | "facts"
  | "printingsReady"
  | "dataFailed"
  | "retryData"
  | "restrictions"
  | "construction"
  | "problems"
  | "uiLanguage"
  | "textLang"
  | "nameDisplay"
  | "describeProblem"
  | "openCard"
  | "highlight"
  | "focusCard"
  | "pickLeader"
>

/** The editing actions over one deck; `save` stores each changed deck. */
export function createDeckEditor(
  view: EditorView,
  checkDate: string,
  save: (deck: Deck) => void,
): DeckEditor {
  const { deck, facts } = view
  const index = view.construction.state === "ready" ? view.construction.index : undefined
  type CopyGroup = { count: number; own: number | undefined }
  const groups = { main: new Map<number, CopyGroup>(), evolve: new Map<number, CopyGroup>() }
  const singletonExceptions: ReadonlySet<number>[] = []
  for (const section of ["main", "evolve"] as const)
    for (const entry of deck[section]) {
      const card = index?.card(entry.cardId)
      if (!card) continue
      if (section === "main" && card.singletonExcept) singletonExceptions.push(card.singletonExcept)
      const group = groups[section].get(card.name) ?? { count: 0, own: undefined }
      group.count += entry.count
      group.own ??= card.copies?.[section]
      groups[section].set(card.name, group)
    }
  const change = (patch: DeckPatch) => {
    save(editDeck(deck, patch, new Date()))
  }
  const placement = (cardId: string): Placement => {
    const info = facts?.factsOf(cardId)
    return info ? (index?.card(cardId)?.zone ?? placementOf(info)) : "none"
  }
  const nameOf = (cardId: string) => facts?.factsOf(cardId)?.name
  // A mismatched imported leader must not set the class allowed for new cards.
  const deckWithoutMismatch = view.problems.some(
    (problem) => problem.kind === "leaderClassMismatch",
  )
    ? { ...deck, leader: null }
    : deck
  const problemsWithoutMismatch =
    index && deckWithoutMismatch !== deck
      ? deckProblems(deckWithoutMismatch, index, checkDate, nameOf)
      : view.problems
  const statusOf = (cardId: string): CardStatus => {
    const isLeader = deck.leader?.cardId === cardId
    const sideCount = countOf(deck.side, cardId)
    const slot = placement(cardId)
    if (slot === "leader" || slot === "none")
      return { placement: slot, count: 0, sideCount, limit: 0, isLeader }
    const count = countOf(deck[slot], cardId)
    const card = index?.card(cardId)
    const group = card ? groups[slot].get(card.name) : undefined
    const sameNameLimit = card
      ? sameNameCopyLimit(card.name, group?.own ?? card.copies?.[slot], singletonExceptions).limit
      : SAME_NAME_LIMIT
    return {
      placement: slot,
      count,
      sideCount,
      limit: Math.min(sameNameLimit, copyLimit(view.restrictions.get(cardId)) ?? sameNameLimit),
      sameNameCount: group?.count !== count ? group?.count : undefined,
      isLeader,
    }
  }
  const leaderEntry = (cardId: string, printingId: string | undefined) =>
    printingId === undefined ? { cardId } : { cardId, printingId }
  const addition = (
    cardId: string,
    printingId: string | undefined,
    slot = placement(cardId),
    copies = 1,
  ): Addition => {
    if (slot === "none") return { block: "notAllowedHint" }
    if (slot !== placement(cardId)) {
      const [kind, clause] =
        slot === "main"
          ? (["mainWrongCard", "6.1.1.2"] as const)
          : slot === "evolve"
            ? (["evolveWrongCard", "6.1.1.3"] as const)
            : (["leaderNotLeader", "6.1.1.1"] as const)
      return {
        block: {
          kind,
          clause,
          severity: "error",
          cardIds: [cardId],
          values: { name: nameOf(cardId) ?? cardId },
        },
      }
    }
    const patch =
      slot === "leader"
        ? { leader: leaderEntry(cardId, printingId) }
        : {
            [slot]: withCount(deck[slot], cardId, countOf(deck[slot], cardId) + copies, printingId),
          }
    if (!index)
      return deck.format !== "standard"
        ? { patch }
        : { block: view.construction.state === "failed" ? "rulesFailed" : "rulesLoading" }

    const candidate = { ...(slot === "leader" ? deck : deckWithoutMismatch), ...patch }
    const existing = slot === "leader" ? view.problems : problemsWithoutMismatch
    const next = deckProblems(candidate, index, checkDate, nameOf).filter((problem) =>
      ADDITION_ERRORS.has(problem.kind),
    )
    const target = next.find(
      (problem) => appliesToSlot(problem, slot) && problem.cardIds.includes(cardId),
    )
    if (target) return { block: target }
    // A leader or a card with a text limit can also make other cards illegal.
    const introduced = next.find(
      (problem) =>
        !existing.some(
          (previous) =>
            previous.kind === problem.kind &&
            previous.values["section"] === problem.values["section"] &&
            previous.values["limit"] === problem.values["limit"] &&
            problem.cardIds.every((id) => previous.cardIds.includes(id)),
        ),
    )
    return introduced ? { block: introduced } : { patch }
  }
  const returning = (
    cardId: string,
  ): { readonly remaining: number; readonly result: Addition } | undefined => {
    const entry = deck.side.find((row) => row.cardId === cardId)
    if (!entry) return undefined
    const slot = placement(cardId)
    if (slot === "leader" && deck.leader?.cardId === cardId)
      return { remaining: entry.count, result: { block: "leaderAlreadySet" } }
    const copies = slot === "leader" ? 1 : entry.count
    const alreadyInDeck =
      slot === "main" || slot === "evolve" ? countOf(deck[slot], cardId) > 0 : false
    return {
      remaining: entry.count - copies,
      result: addition(cardId, alreadyInDeck ? undefined : entry.printingId, slot, copies),
    }
  }
  const sideWithCopies = (cardId: string, count: number, printingId: string | undefined) => {
    const previous = countOf(deck.side, cardId)
    return withCount(deck.side, cardId, previous + count, previous > 0 ? undefined : printingId)
  }
  return {
    ...view,
    statusOf,
    addBlock: (cardId, printingId, slot) => {
      const result = addition(cardId, printingId, slot)
      return "block" in result ? result.block : undefined
    },
    addToSide: (cardId, printingId) => {
      change({ side: sideWithCopies(cardId, 1, printingId) })
    },
    add: (cardId, printingId) => {
      const result = addition(cardId, printingId)
      if ("patch" in result) change(result.patch)
    },
    remove: (cardId) => {
      const status = statusOf(cardId)
      if ((status.placement === "main" || status.placement === "evolve") && status.count > 0)
        change({ [status.placement]: withCount(deck[status.placement], cardId, status.count - 1) })
    },
    setCount: (section, cardId, count) => {
      const previous = countOf(deck[section], cardId)
      if (section === "side" || count <= previous) {
        change({ [section]: withCount(deck[section], cardId, count) })
        return
      }
      const result = addition(cardId, undefined, section, count - previous)
      if ("patch" in result) change(result.patch)
    },
    setLeader: (cardId, printingId) => {
      if (cardId === null) {
        change({ leader: null })
        return
      }
      const result = addition(cardId, printingId, "leader")
      if ("patch" in result) change(result.patch)
    },
    setPrinting: (section, cardId, printingId) => {
      if (section !== "leader")
        change({ [section]: withPrinting(deck[section], cardId, printingId) })
      else if (deck.leader?.cardId === cardId) change({ leader: leaderEntry(cardId, printingId) })
    },
    moveInBlock: (cardId) => {
      const move = returning(cardId)
      return move && "block" in move.result ? move.result.block : undefined
    },
    moveIn: (cardId) => {
      const move = returning(cardId)
      if (move && "patch" in move.result)
        change({ ...move.result.patch, side: withCount(deck.side, cardId, move.remaining) })
    },
    entryProblem: (slot, cardId) =>
      view.problems.find(
        (problem) =>
          ADDITION_ERRORS.has(problem.kind) &&
          appliesToSlot(problem, slot) &&
          problem.cardIds.includes(cardId),
      ),
    moveToSide: (slot, cardId) => {
      if (slot === "leader") {
        if (deck.leader?.cardId === cardId)
          change({ leader: null, side: sideWithCopies(cardId, 1, deck.leader.printingId) })
        return
      }
      const entry = deck[slot].find((row) => row.cardId === cardId)
      if (entry)
        change({
          [slot]: withCount(deck[slot], cardId, 0),
          side: sideWithCopies(cardId, entry.count, entry.printingId),
        })
    },
    rename: (name) => {
      change({ name })
    },
  }
}
