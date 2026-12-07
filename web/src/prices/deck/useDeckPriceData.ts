import { useEffect, useMemo } from "react"

import { useCardSnapshot } from "../../app/snapshot"
import { type CardSummary, type ImageIndex, nameOf } from "../../data"
import type { DeckCodePayload } from "../../domain/deck/code"
import { displayName, UI_TEXT_LANG } from "../../domain/nameDisplay"
import { currentUiLanguage } from "../../i18n"
import { useDeckData } from "../../pages/decks/useDeckData"
import { usePrefs } from "../../settings"
import { nextOfferStaleAt, offerStale, shownShops } from "../compare"
import type { Offer, Shops } from "../data"
import { usePricePrefs } from "../prefs"
import { resultOf, usePriceFiles } from "../usePriceFiles"
import { usePriceIndex } from "../usePriceIndex"
import { type Lot, lotsOf } from "./calc"
import { fill, useDeckPriceCopy } from "./copy"
import { deckPriceCards, type DeckPriceInput } from "./deck-cards"

export type DeckPriceData =
  | { readonly state: "cards" }
  | { readonly state: "prices" }
  | { readonly state: "failed"; readonly retry: () => void }
  | {
      readonly state: "ready"
      readonly input: DeckPriceInput
      readonly codeCards: DeckPriceInput["cards"]
      readonly side: { readonly state: "ready" | "loading" | "failed"; readonly retry: () => void }
      /** Buyable lots of every printing in every grade; the page applies the accepted grades. */
      readonly lots: ReadonlyMap<number, readonly Lot[]>
      readonly shops: Shops
      /** Shops the price data lists and the settings do not hide, in the data's order. */
      readonly listed: readonly string[]
      readonly summaryOf: (printingId: string | undefined) => CardSummary | undefined
      readonly typeLabel: (code: string) => string
      readonly images: ImageIndex | undefined
    }

export function useDeckPriceData(payload: DeckCodePayload, includeSide: boolean): DeckPriceData {
  const data = useDeckData(payload.edition)
  const { catalog } = useCardSnapshot()
  const appPrefs = usePrefs()
  const pricePrefs = usePricePrefs()
  const { unknownPrinting } = useDeckPriceCopy()
  const uiLanguage = currentUiLanguage(appPrefs.uiLanguage)
  const textLang = UI_TEXT_LANG[uiLanguage]
  const facts = data.printingsReady ? data.facts : null

  // Both readings come from the same files, so turning the maybeboard on or off never reloads.
  const inputs = useMemo(() => {
    if (facts === null || catalog === null) return null
    const index = catalog.index
    const read = (includeSide: boolean) =>
      deckPriceCards(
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
          unknownName: (id) => fill(unknownPrinting, { id }),
        },
      )
    return { main: read(false), all: read(true) }
  }, [facts, catalog, payload, uiLanguage, textLang, appPrefs.nameDisplay, unknownPrinting])

  const status = usePriceIndex()
  const { index, now, refreshClock } = status
  const keysOf = (families: readonly string[]) =>
    families.flatMap((family) => {
      const files =
        index && Object.hasOwn(index.families, family) ? index.families[family] : undefined
      return files?.latest ? [files.latest] : []
    })
  const latestKeys = keysOf(inputs?.all.families ?? [])
  const keys = index === undefined ? [] : [index.shops, ...latestKeys]
  const resources = usePriceFiles(keys, keys, status)
  const shops = resultOf(resources.files, index?.shops, "shops")

  const offers = new Map<number, readonly Offer[]>()
  for (const key of latestKeys) {
    const latest = resultOf(resources.files, key, "latest").value
    for (const [id, printing] of Object.entries(latest?.printings ?? {}))
      offers.set(Number(id), printing.offers)
  }
  const deckOffers = (inputs?.all.cards ?? []).flatMap((card) =>
    card.printings.flatMap((printing) => offers.get(printing.intId) ?? []),
  )
  const nextStaleAt = nextOfferStaleAt(deckOffers, now, index)
  useEffect(() => {
    if (!Number.isFinite(nextStaleAt)) return
    let timer: ReturnType<typeof setTimeout> | undefined
    const check = () => {
      const left = nextStaleAt - Date.now()
      if (left <= 0) refreshClock()
      else timer = setTimeout(check, Math.min(left, 2_147_483_647))
    }
    check()
    return () => {
      clearTimeout(timer)
    }
  }, [nextStaleAt, refreshClock])

  const lots = new Map<number, Lot[]>()
  if (index !== undefined) {
    const isStale = (offer: Offer) => offerStale(offer, now, index)
    for (const [id, list] of offers) lots.set(id, lotsOf(id, list, isStale))
  }
  const listed =
    index !== undefined && shops.value !== undefined
      ? shownShops(index, shops.value).filter((id) => !pricePrefs.hiddenShops.includes(id))
      : []

  if (data.failed) return { state: "failed", retry: data.retry }
  if (inputs === null || catalog === null || facts === null) return { state: "cards" }
  const latest = (keys: readonly string[]) =>
    keys.map((key) => resultOf(resources.files, key, "latest"))
  const main = latest(keysOf(inputs.main.families))
  if (status.unavailable || shops.failed || main.some((file) => file.failed))
    return { state: "failed", retry: resources.retry }
  if (index === undefined || shops.value === undefined || main.some((file) => file.loading))
    return { state: "prices" }
  const all = latest(latestKeys)
  const side = all.some((file) => file.failed)
    ? "failed"
    : all.some((file) => file.loading)
      ? "loading"
      : "ready"
  const catalogIndex = catalog.index
  return {
    state: "ready",
    input: includeSide && side === "ready" ? inputs.all : inputs.main,
    codeCards: inputs.all.cards,
    side: { state: side, retry: resources.retry },
    lots,
    shops: shops.value,
    listed,
    images: data.images,
    summaryOf: (printingId) => (printingId === undefined ? undefined : catalog.summary(printingId)),
    typeLabel: (code) => {
      const row = catalogIndex.vocabulary("type", code)
      const label = row ? nameOf(catalogIndex, row, "label") : undefined
      return label?.translations[textLang] ?? label?.original.text ?? code
    },
  }
}
