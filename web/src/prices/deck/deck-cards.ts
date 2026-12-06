// A deck code as the cards and printings a quote prices. Pure: the catalog and the deck facts come
// in as plain lookups, so the Discord bot can build the same input from its own snapshot.

import type { CardSummary, Row } from "../../data"
import type { DeckCodePayload } from "../../domain/deck/code"
import { filterRarity, PREMIUM_RARITY } from "../../domain/rarityFilter"
import type { DeckPriceCard, DeckPriceSection } from "./calc"

interface PrintingFact {
  readonly id: string
  readonly cardNo: string
  readonly rarityCode: string | null
  readonly summary: CardSummary | undefined
}

export interface DeckCardLookup {
  readonly printingByIntId: (
    intId: number,
  ) => { readonly cardId: string; readonly printingId: string } | undefined
  readonly factsOf: (cardId: string) =>
    | {
        readonly name: string
        readonly summary: CardSummary | undefined
        readonly printings: readonly PrintingFact[]
      }
    | undefined
  readonly card: (cardId: string) => Row | undefined
  readonly printing: (printingId: string) => Row | undefined
  readonly family: (setId: string) => Row | undefined
}

export interface DeckPriceInput {
  readonly cards: readonly DeckPriceCard[]
  /** Family codes of the price files the cards are in. */
  readonly families: readonly string[]
  /** Copies whose printing the snapshot does not know. */
  readonly unresolved: number
}

const text = (value: unknown): string => (typeof value === "string" ? value : "")

/** Rarity filter token of a printing: the ladder code, `premium`, `pr` or `unrated`. */
function rarityTokenOf(
  printing: { readonly rarityCode: string | null; readonly premium?: boolean | null | undefined },
  owner: string | undefined,
): string {
  if (printing.premium === true) return PREMIUM_RARITY
  return filterRarity({ rarityCode: printing.rarityCode, owner }).rarity
}

export function deckPriceCards(
  payload: DeckCodePayload,
  lookup: DeckCardLookup,
  options: {
    readonly includeSide: boolean
    readonly nameOf: (summary: CardSummary | undefined, fallback: string) => string
    readonly rarityOf: (summary: CardSummary | undefined, code: string | null) => string
  },
): DeckPriceInput {
  const byCard = new Map<string, { sections: Set<DeckPriceSection>; copies: Map<number, number> }>()
  let unresolved = 0
  const add = (section: DeckPriceSection, intId: number, count: number) => {
    const printing = lookup.printingByIntId(intId)
    if (printing === undefined) {
      unresolved += count
      return
    }
    const entry = byCard.get(printing.cardId) ?? {
      sections: new Set<DeckPriceSection>(),
      copies: new Map<number, number>(),
    }
    entry.sections.add(section)
    entry.copies.set(intId, (entry.copies.get(intId) ?? 0) + count)
    byCard.set(printing.cardId, entry)
  }
  if (payload.leader !== null) add("leader", payload.leader, 1)
  for (const card of payload.main) add("main", card.intId, card.count)
  for (const card of payload.evolve) add("evolve", card.intId, card.count)
  if (options.includeSide) for (const card of payload.side) add("side", card.intId, card.count)

  const families = new Set<string>()
  const cards = [...byCard].flatMap(([cardId, entry]): DeckPriceCard[] => {
    const facts = lookup.factsOf(cardId)
    if (facts === undefined) {
      for (const count of entry.copies.values()) unresolved += count
      return []
    }
    // Prices are filed under the card's home family, reprints included.
    const family = text(lookup.family(text(lookup.card(cardId)?.["home_set_id"]))?.["code"])
    if (family !== "") families.add(family)
    const printings = facts.printings.flatMap((printing) => {
      const row = lookup.printing(printing.id)
      const intId = row?.["int_id"]
      if (typeof intId !== "number") return []
      const owner = text(lookup.family(text(row?.["home_set_id"]))?.["code"]) || undefined
      return [
        {
          intId,
          printingId: printing.id,
          cardNo: printing.cardNo,
          rarity: options.rarityOf(printing.summary, printing.rarityCode),
          rarityToken: rarityTokenOf(
            { rarityCode: printing.rarityCode, premium: printing.summary?.premium },
            owner,
          ),
        },
      ]
    })
    return [
      {
        key: cardId,
        name: options.nameOf(facts.summary, facts.name),
        sections: [...entry.sections],
        codeCopies: entry.copies,
        printings,
      },
    ]
  })
  return { cards, families: [...families].sort(), unresolved }
}
