import type { CardRestriction } from "../../data"
import { activeRestrictions, type ConstructionIndex } from "../../domain/deck/construction"
import type { Deck } from "../../domain/deck/types"

export function deckPoolRestrictions(
  index: ConstructionIndex | undefined,
  format: Deck["format"],
  date: string,
  cardIds: Iterable<string>,
): ReadonlyMap<string, readonly CardRestriction[]> {
  const details = new Map<string, readonly CardRestriction[]>()
  if (!index || format !== "standard") return details
  const active = activeRestrictions(index.formats.get(format), date)
  if (active.length === 0) return details
  for (const cardId of cardIds) {
    const card = index.card(cardId)
    if (card?.zone !== "main" && card?.zone !== "evolve") continue
    const matches = active.filter((restriction) =>
      restriction.members.some(
        ({ name, scope }) => card.name === name && (scope === "all" || scope === card.zone),
      ),
    )
    if (matches.length > 0)
      details.set(
        cardId,
        matches.map((restriction) => ({
          id: restriction.id,
          formatCode: format,
          maxCopies: restriction.max,
          effectiveFrom: restriction.from,
          sourceUrl: null,
          asOf: date,
          checkedForDeck: true,
        })),
      )
  }
  return details
}
