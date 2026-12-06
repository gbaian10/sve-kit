import { useMemo } from "react"

import { useCardSnapshot } from "../../app/snapshot"
import { type CardSummary, type ImageIndex, nameOf } from "../../data"
import type { DeckCodePayload } from "../../domain/deck/code"
import { displayName, UI_TEXT_LANG } from "../../domain/nameDisplay"
import { currentUiLanguage } from "../../i18n"
import { useDeckData, useDeckImages } from "../../pages/decks/useDeckData"
import { usePrefs } from "../../settings"
import { offerStale, shownShops } from "../compare"
import type { Offer, Shops } from "../data"
import { usePricePrefs } from "../prefs"
import { resultOf, usePriceFiles } from "../usePriceFiles"
import { usePriceIndex } from "../usePriceIndex"
import { type Lot, lotsOf } from "./calc"
import { deckPriceCards, type DeckPriceInput } from "./deck-cards"
import { conditionIds } from "./filters"

export type DeckPriceData =
  | { readonly state: "cards" }
  | { readonly state: "prices" }
  | { readonly state: "failed"; readonly retry: () => void }
  | {
      readonly state: "ready"
      readonly input: DeckPriceInput
      readonly lots: ReadonlyMap<number, readonly Lot[]>
      readonly conditions: readonly string[]
      readonly shops: Shops
      /** Shops the price data lists and the settings do not hide, in the data's order. */
      readonly listed: readonly string[]
      readonly summaryOf: (printingId: string | undefined) => CardSummary | undefined
      readonly typeLabel: (code: string) => string
      readonly images: ImageIndex | undefined
    }

/** The deck's cards, the price files they are in, and the lots the accepted conditions allow. */
export function useDeckPriceData(
  payload: DeckCodePayload,
  includeSide: boolean,
  accepted: ReadonlySet<string>,
): DeckPriceData {
  const data = useDeckData(payload.edition)
  const { catalog } = useCardSnapshot()
  const appPrefs = usePrefs()
  const pricePrefs = usePricePrefs()
  const uiLanguage = currentUiLanguage(appPrefs.uiLanguage)
  const textLang = UI_TEXT_LANG[uiLanguage]
  const facts = data.printingsReady ? data.facts : null

  const input = useMemo(() => {
    if (facts === null || catalog === null) return null
    const index = catalog.index
    return deckPriceCards(
      payload,
      {
        printingByIntId: facts.printingByIntId,
        factsOf: facts.factsOf,
        card: index.card,
        printing: index.printing,
        family: index.family,
      },
      {
        includeSide,
        nameOf: (summary, fallback) =>
          summary
            ? displayName(summary.name, uiLanguage, appPrefs.nameDisplay).primary.text
            : fallback,
        rarityOf: (summary, code) =>
          summary?.rarity?.translations[textLang] ?? summary?.rarity?.original.text ?? code ?? "",
      },
    )
  }, [facts, catalog, payload, includeSide, uiLanguage, textLang, appPrefs.nameDisplay])

  // Image rows for the printings shown: the code's first, then the other printings of each card.
  const imageDeck = useMemo(() => {
    const entries = (input?.cards ?? []).flatMap((card) =>
      card.printings
        .toSorted(
          (a, b) => Number(card.codeCopies.has(b.intId)) - Number(card.codeCopies.has(a.intId)),
        )
        .flatMap((printing) =>
          printing.printingId === undefined
            ? []
            : [{ cardId: card.key, count: 1, printingId: printing.printingId }],
        ),
    )
    return {
      edition: payload.edition,
      leader: null,
      main: entries,
      evolve: [],
      side: [],
    }
  }, [input, payload.edition])
  const { images } = useDeckImages(imageDeck, facts, data.images)

  const status = usePriceIndex()
  const { index, now } = status
  const latestKeys = (input?.families ?? []).flatMap((family) => {
    const files =
      index && Object.hasOwn(index.families, family) ? index.families[family] : undefined
    return files?.latest ? [files.latest] : []
  })
  const keys = index === undefined ? [] : [index.shops, ...latestKeys]
  const resources = usePriceFiles(keys, keys, status)
  const shops = resultOf(resources.files, index?.shops, "shops")

  // Plain derivations: the React Compiler memoizes them on the files and prefs they read.
  const offers = new Map<number, readonly Offer[]>()
  for (const key of latestKeys) {
    const latest = resultOf(resources.files, key, "latest").value
    for (const [id, printing] of Object.entries(latest?.printings ?? {}))
      offers.set(Number(id), printing.offers)
  }
  const lots = new Map<number, Lot[]>()
  if (index !== undefined) {
    const filter = {
      conditions: accepted,
      isStale: (offer: Offer) => offerStale(offer, now, index),
      unknownStock: 1,
    }
    for (const [id, list] of offers) lots.set(id, lotsOf(id, list, filter))
  }
  const conditions = conditionIds(
    (input?.cards ?? []).flatMap((card) =>
      card.printings.flatMap((printing) => offers.get(printing.intId) ?? []),
    ),
  )
  const listed =
    index !== undefined && shops.value !== undefined
      ? shownShops(index, shops.value).filter((id) => !pricePrefs.hiddenShops.includes(id))
      : []

  if (data.failed) return { state: "failed", retry: data.retry }
  if (input === null || catalog === null) return { state: "cards" }
  const latest = latestKeys.map((key) => resultOf(resources.files, key, "latest"))
  if (status.unavailable || shops.failed || latest.some((file) => file.failed))
    return { state: "failed", retry: resources.retry }
  if (index === undefined || shops.value === undefined || latest.some((file) => file.loading))
    return { state: "prices" }
  const catalogIndex = catalog.index
  return {
    state: "ready",
    input,
    lots,
    conditions,
    shops: shops.value,
    listed,
    images,
    summaryOf: (printingId) => (printingId === undefined ? undefined : catalog.summary(printingId)),
    typeLabel: (code) => {
      const row = catalogIndex.vocabulary("type", code)
      const label = row ? nameOf(catalogIndex, row, "label") : undefined
      return label?.translations[textLang] ?? label?.original.text ?? code
    },
  }
}
