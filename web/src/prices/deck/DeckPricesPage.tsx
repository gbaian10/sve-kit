import { Download, Printer } from "lucide-react"
import { useId, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { useSearchParams } from "react-router"

import { Badge } from "../../components/ui/Badge"
import { Button } from "../../components/ui/Button"
import { Notice } from "../../components/ui/Notice"
import { deckCodeOf, type DeckCodePayload, decodeDeckCode } from "../../domain/deck/code"
import { PageTitle } from "../../pages/PageTitle"
import { usePriceCopy } from "../copy"
import { shopEntry } from "../data"
import { itemLink } from "../links"
import { usePricePrefs } from "../prefs"
import { AcceptFilters } from "./AcceptFilters"
import {
  acceptedLots,
  CONDITION_GRADES,
  conditionAccepted,
  copiesOf,
  type DeckPriceSection,
  type Lot,
  lowerGradeLot,
  presetChoices,
  presetOf,
  type PrintingChoice,
  type PrintingPreset,
  type PrintingSelection,
  quoteDeck,
  type ShopMode,
} from "./calc"
import { fill, useDeckPriceCopy } from "./copy"
import { quoteCsv } from "./csv"
import { rarityIds } from "./filters"
import { setDeckEdits, useDeckEdits, useDeckPricePrefs } from "./prefs"
import { PricingControls } from "./PricingControls"
import { QuoteDetails } from "./QuoteDetails"
import { MissingList, PresetCompare, QuoteSummary } from "./QuoteSummary"
import { type DeckPriceData, useDeckPriceData } from "./useDeckPriceData"

const CODE_PARAM = "d"

function readCode(text: string): DeckCodePayload | "bad" | null {
  if (text.trim() === "") return null
  const code = deckCodeOf(text)
  if (code === undefined) return "bad"
  try {
    return decodeDeckCode(code)
  } catch {
    return "bad"
  }
}

function download(name: string, csv: string) {
  // The byte-order mark makes spreadsheet apps read the file as UTF-8.
  const url = URL.createObjectURL(new Blob(["﻿" + csv], { type: "text/csv;charset=utf-8" }))
  const link = document.createElement("a")
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

export function DeckPricesPage() {
  const copy = useDeckPriceCopy()
  const prefs = usePricePrefs()
  const [params, setParams] = useSearchParams()
  const param = params.get(CODE_PARAM) ?? ""
  const code = deckCodeOf(param) ?? param
  const [draft, setDraft] = useState({ param, text: param })
  const text = draft.param === param ? draft.text : param
  const payload = useMemo(() => readCode(param), [param])
  const inputId = useId()

  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault()
    const next = new URLSearchParams(params)
    next.set(CODE_PARAM, deckCodeOf(text) ?? text.trim())
    setParams(next)
  }

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 pb-10">
      <div className="flex flex-wrap items-center gap-3">
        <PageTitle>{copy.title}</PageTitle>
        <Badge tone="warning">{copy.devOnly}</Badge>
      </div>
      {!prefs.enabled ? (
        <Notice tone="info">{copy.notEnabled}</Notice>
      ) : (
        <>
          <p className="text-14 text-pretty text-text-2 print:hidden">{copy.intro}</p>
          <form onSubmit={submit} className="flex flex-wrap items-end gap-2 print:hidden">
            <label htmlFor={inputId} className="sr-only">
              {copy.codeLabel}
            </label>
            <textarea
              id={inputId}
              rows={1}
              value={text}
              onChange={(event) => {
                setDraft({ param, text: event.target.value })
              }}
              onKeyDown={(event) => {
                // A code is one line; Enter reads it like the button.
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault()
                  event.currentTarget.form?.requestSubmit()
                }
              }}
              placeholder={copy.codeLabel}
              autoComplete="off"
              spellCheck={false}
              className="field-sizing-content min-h-10 min-w-0 flex-1 basis-64 resize-none rounded-control border border-border bg-surface-1 px-3 py-2 font-mono text-13 break-all"
            />
            <Button type="submit" variant="primary">
              {copy.read}
            </Button>
          </form>
          {payload === "bad" && (
            <Notice tone="danger" role="alert">
              {copy.badCode}
            </Notice>
          )}
          {payload !== null && payload !== "bad" && payload.edition === "en" && (
            <Notice tone="warning" role="alert">
              {copy.enDeck}
            </Notice>
          )}
          {payload !== null && payload !== "bad" && payload.edition === "jp" && (
            <DeckQuote key={code} code={code} payload={payload} />
          )}
        </>
      )}
    </div>
  )
}

interface QuoteSelection {
  readonly base: PrintingPreset
  readonly overrides: ReadonlyMap<string, PrintingSelection>
  readonly chosen: readonly string[] | null
  /** Lower grades the reader allowed for single cards. */
  readonly grades: ReadonlyMap<string, ReadonlySet<string>>
}

function DeckQuote({
  code,
  payload,
}: {
  readonly code: string
  readonly payload: DeckCodePayload
}) {
  const copy = useDeckPriceCopy()
  const { t } = useTranslation()
  const { t: priceText } = usePriceCopy()
  const [includeSide, setIncludeSide] = useState(false)
  const [selection, setSelection] = useState<QuoteSelection>({
    base: "code",
    overrides: new Map(),
    chosen: null,
    grades: new Map(),
  })
  const data = useDeckPriceData(payload, includeSide)

  if (data.state === "failed")
    return (
      <Notice
        tone="danger"
        role="alert"
        actions={<Button onClick={data.retry}>{priceText.retry}</Button>}
      >
        {priceText.unavailable}
      </Notice>
    )
  if (data.state === "cards") return <p role="status">{copy.loadingCards}</p>
  if (data.state === "prices") return <p role="status">{priceText.loading}</p>
  return (
    <ReadyQuote
      code={code}
      payload={payload}
      data={data}
      includeSide={includeSide}
      onIncludeSide={setIncludeSide}
      selection={selection}
      onSelection={setSelection}
      sectionLabel={(section) =>
        section === "leader" ? t("decks.leader") : t(`decks.section.${section}`)
      }
      editionLabel={t(`options.edition.${payload.edition}`)}
    />
  )
}

function ReadyQuote({
  code,
  payload,
  data,
  includeSide,
  onIncludeSide,
  selection,
  onSelection,
  sectionLabel,
  editionLabel,
}: {
  readonly code: string
  readonly payload: DeckCodePayload
  readonly data: Extract<DeckPriceData, { state: "ready" }>
  readonly includeSide: boolean
  readonly onIncludeSide: (include: boolean) => void
  readonly selection: QuoteSelection
  readonly onSelection: (selection: QuoteSelection) => void
  readonly sectionLabel: (section: DeckPriceSection) => string
  readonly editionLabel: string
}) {
  const copy = useDeckPriceCopy()
  const prefs = useDeckPricePrefs()
  const { t: priceText } = usePriceCopy()
  const edits = useDeckEdits(code)
  const { listed } = data
  const listedCards = useMemo(
    () => data.input.cards.filter((card) => !edits.removed.includes(card.key)),
    [data.input.cards, edits.removed],
  )
  const cards = useMemo(
    () => listedCards.filter((card) => !edits.excluded.includes(card.key)),
    [listedCards, edits.excluded],
  )
  const excludedCards = listedCards.filter((card) => edits.excluded.includes(card.key))
  const editedCopies = (keys: readonly string[]) =>
    data.codeCards
      .filter((card) => keys.includes(card.key))
      .reduce((sum, card) => sum + copiesOf(card), 0)
  const shopName = (id: string) => shopEntry(data.shops, id)?.name ?? id

  const allowed = useMemo(
    () => listed.filter((id) => !prefs.excludedShops.includes(id)),
    [listed, prefs.excludedShops],
  )
  const allowedSet = useMemo(() => new Set(allowed), [allowed])
  const rarityList = useMemo(() => rarityIds(cards), [cards])
  const rarities = useMemo(
    () => new Set(rarityList.filter((id) => !prefs.excludedRarities.includes(id))),
    [rarityList, prefs.excludedRarities],
  )
  const conditions = useMemo(() => new Set(prefs.conditions), [prefs.conditions])
  const shipping = useMemo(() => new Map(Object.entries(prefs.shipping)), [prefs.shipping])

  const { base, overrides, chosen, grades } = selection
  const lots = useMemo(
    () => acceptedLots(cards, data.lots, conditions, grades),
    [cards, data.lots, conditions, grades],
  )

  const presets = useMemo(
    () => ({
      code: presetChoices("code", cards, lots, allowed, rarities),
      budget: presetChoices("budget", cards, lots, allowed, rarities),
      premium: presetChoices("premium", cards, lots, allowed, rarities),
    }),
    [cards, lots, allowed, rarities],
  )
  const choices = useMemo(() => {
    const next = new Map(presets[base])
    for (const [key, override] of overrides) {
      const choice = override === "premium" ? presets.premium.get(key) : override
      if (next.has(key) && choice !== undefined) next.set(key, choice)
    }
    return next
  }, [presets, base, overrides])
  const preset = presetOf(choices, presets)

  const quoteWith = useMemo(
    () => (set: ReadonlyMap<string, PrintingChoice>, mode: ShopMode) =>
      quoteDeck({
        cards,
        lots,
        choices: set,
        shops: allowed,
        rarities,
        outsideRarity: prefs.outsideRarity,
        shipping,
        mode,
      }),
    [cards, lots, allowed, rarities, prefs.outsideRarity, shipping],
  )
  const maxShops = Number(prefs.maxShops)
  const cheapest = useMemo(
    () => quoteWith(choices, { kind: "cheapest", maxShops }),
    [quoteWith, choices, maxShops],
  )
  const chosenShops = useMemo(
    () => chosen ?? cheapest.shops.map((shop) => shop.shop),
    [chosen, cheapest],
  )
  const chosenQuote = useMemo(
    () => quoteWith(choices, { kind: "chosen", shops: chosenShops }),
    [quoteWith, choices, chosenShops],
  )
  const shown = prefs.mode === "cheapest" ? cheapest : chosenQuote
  const compare = useMemo(
    () =>
      (["code", "budget", "premium", "custom"] as const)
        .filter((name) => name !== "custom" || preset === "custom")
        .map((name) => {
          const set = name === "custom" ? choices : presets[name]
          return {
            name,
            limited: name === preset ? cheapest : quoteWith(set, { kind: "cheapest", maxShops }),
            chosen:
              name === preset
                ? chosenQuote
                : quoteWith(set, { kind: "chosen", shops: chosenShops }),
          }
        }),
    [quoteWith, presets, choices, preset, cheapest, chosenQuote, maxShops, chosenShops],
  )

  const lowerGrades = useMemo(() => {
    const found = new Map<string, Lot>()
    const offerShops =
      prefs.mode === "chosen"
        ? new Set(chosenShops.filter((shop) => allowedSet.has(shop)))
        : allowedSet
    for (const row of shown.cards) {
      if (row.missing === 0 || row.blocked === row.missing) continue
      const lot = lowerGradeLot(row, data.lots, conditions, offerShops, grades.get(row.card.key))
      if (lot !== undefined) found.set(row.card.key, lot)
    }
    return found
  }, [shown, conditions, grades, data.lots, allowedSet, prefs.mode, chosenShops])
  const lowerCopies = shown.cards.reduce(
    (sum, row) =>
      sum +
      row.lines.reduce(
        (lines, line) =>
          lines + (conditionAccepted(conditions, line.lot.condition) ? 0 : line.copies),
        0,
      ),
    0,
  )
  const setGrades = (key: string, extra: ReadonlySet<string> | undefined) => {
    const next = new Map(grades)
    if (extra === undefined) next.delete(key)
    else next.set(key, extra)
    onSelection({ ...selection, grades: next })
  }

  const exportCsv = () => {
    const csv = quoteCsv(
      shown,
      {
        header: copy.csvHeader.split(","),
        section: sectionLabel,
        shopName,
        link: (lot, cardNo) => {
          const shop = shopEntry(data.shops, lot.shop)
          return (shop && itemLink(lot.itemId, shop, cardNo)) ?? ""
        },
        missing: copy.csvMissing,
        noPrice: copy.csvNoPrice,
        blocked: copy.csvBlocked,
        replaced: (cardNos) => fill(copy.replacedNote, { cardNo: cardNos }),
        stockAtLeast: copy.stockAtLeast,
        stockUnknown: copy.stockUnknown,
        shipping: copy.shipping,
        total: copy.total,
        incomplete: copy.csvIncomplete,
      },
      { cards: listedCards, excludedNote: copy.excludedNote },
    )
    download(fill(copy.csvFile, { name: payload.name.trim() || copy.unnamed }), csv)
  }

  const excludedCount = editedCopies(edits.excluded)
  const removedCount = editedCopies(edits.removed)

  return (
    <>
      {includeSide && data.side.state !== "ready" && (
        <Notice
          tone={data.side.state === "failed" ? "warning" : "info"}
          role="status"
          actions={
            data.side.state === "failed" ? (
              <Button onClick={data.side.retry}>{priceText.retry}</Button>
            ) : undefined
          }
        >
          {data.side.state === "failed" ? copy.sidePricesFailed : copy.sidePricesLoading}
        </Notice>
      )}
      {(excludedCount > 0 || removedCount > 0) && (
        <Notice
          tone="warning"
          role="status"
          actions={
            <Button
              onClick={() => {
                setDeckEdits(code, { excluded: [], removed: [] })
              }}
            >
              {copy.restoreAll}
            </Button>
          }
        >
          {fill(copy.editsNotice, { excluded: excludedCount, removed: removedCount })}
        </Notice>
      )}
      <p className="text-14 font-semibold">
        {fill(copy.deckLine, {
          name: payload.name.trim() || copy.unnamed,
          edition: editionLabel,
          copies: data.input.cards.reduce((sum, card) => sum + copiesOf(card), 0),
        })}
      </p>
      <AcceptFilters
        prefs={prefs}
        conditions={CONDITION_GRADES}
        rarities={rarityList}
        shops={listed}
        acceptedConditions={conditions}
        acceptedRarities={rarities}
        acceptedShops={allowedSet}
        shopName={shopName}
      />
      <PricingControls
        prefs={prefs}
        preset={preset}
        onPreset={(value) => {
          onSelection({ ...selection, base: value, overrides: new Map() })
        }}
        shops={allowed}
        chosen={chosenShops}
        onChosen={(value) => {
          onSelection({ ...selection, chosen: value })
        }}
        shopName={shopName}
        includeSide={includeSide}
        onIncludeSide={onIncludeSide}
      />
      <QuoteSummary quote={shown} lowerCopies={lowerCopies} shopName={shopName} />
      <PresetCompare rows={compare} current={preset} maxShops={prefs.maxShops} />
      <QuoteDetails
        quote={shown}
        imageSize={prefs.images}
        edition={payload.edition}
        context={{
          shops: data.shops,
          shopName,
          sectionLabel,
          summaryOf: data.summaryOf,
          typeLabel: data.typeLabel,
          images: data.images,
          lots,
          allowed: allowedSet,
          rarities,
          choices,
          onChoice: (key, choice) => {
            onSelection({ ...selection, overrides: new Map(overrides).set(key, choice) })
          },
          accepted: conditions,
          extraGrades: grades,
          lowerGrades,
          onUseGrade: (key, grade) => {
            setGrades(key, new Set([...(grades.get(key) ?? []), grade]))
          },
          onUndoGrade: (key) => {
            setGrades(key, undefined)
          },
          cardOrder: data.input.cards.map((card) => card.key),
          excluded: excludedCards,
          onExclude: (key) => {
            setDeckEdits(code, { ...edits, excluded: [...edits.excluded, key] })
          },
          onRestore: (key) => {
            setDeckEdits(code, { ...edits, excluded: edits.excluded.filter((id) => id !== key) })
          },
          onDelete: (key) => {
            setDeckEdits(code, {
              excluded: edits.excluded.filter((id) => id !== key),
              removed: [...edits.removed, key],
            })
          },
        }}
        actions={
          <>
            <Button size="sm" onClick={exportCsv}>
              <Download aria-hidden="true" className="size-4" />
              {copy.exportCsv}
            </Button>
            <Button
              size="sm"
              onClick={() => {
                window.print()
              }}
            >
              <Printer aria-hidden="true" className="size-4" />
              {copy.print}
            </Button>
          </>
        }
      />
      <MissingList quote={shown} />
    </>
  )
}
