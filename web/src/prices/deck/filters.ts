import { orderRarities } from "../../domain/rarityFilter"
import { conditionGroups } from "../compare"
import type { Offer } from "../data"
import type { DeckPriceCard } from "./calc"

export interface FilterOption {
  readonly id: string
  readonly label: string
}

/** The grades the deck's own ordinary listings use, in the price data's order. */
export function conditionIds(offers: readonly Offer[]): string[] {
  return conditionGroups(
    offers.filter((offer) => offer.variant === "" && offer.available),
    [],
  )
}

/** The rarity tokens the deck's printings carry, in the search filter's order. */
export function rarityIds(cards: readonly DeckPriceCard[]): string[] {
  const tokens = new Set(cards.flatMap((card) => card.printings.map((p) => p.rarityToken)))
  return orderRarities([...tokens].map((code) => ({ code }))).map(({ code }) => code)
}

/** What a filter's one-line summary says: all, none, "A–B" for a run of three or more, or a list. */
export type FilterSummary =
  | { readonly kind: "all" }
  | { readonly kind: "none" }
  | { readonly kind: "range"; readonly from: string; readonly to: string }
  | { readonly kind: "list"; readonly labels: readonly string[] }

export function filterSummary(
  options: readonly FilterOption[],
  selected: ReadonlySet<string>,
): FilterSummary {
  const chosen = options.filter((option) => selected.has(option.id))
  const first = chosen[0]
  const last = chosen.at(-1)
  if (first === undefined || last === undefined) return { kind: "none" }
  if (chosen.length === options.length) return { kind: "all" }
  const start = options.indexOf(first)
  const contiguous = chosen.every((option, i) => options[start + i] === option)
  if (contiguous && chosen.length > 2) return { kind: "range", from: first.label, to: last.label }
  return { kind: "list", labels: chosen.map((option) => option.label) }
}

/** An exclusion list after the reader's choice among `ids`, keeping exclusions of other ids. */
export function excludedAfter(
  excluded: readonly string[],
  ids: readonly string[],
  selected: ReadonlySet<string>,
): string[] {
  return [...excluded.filter((id) => !ids.includes(id)), ...ids.filter((id) => !selected.has(id))]
}
