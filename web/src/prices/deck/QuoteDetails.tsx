import { ExternalLink } from "lucide-react"

import { useRecentSummaries } from "../../app/snapshot"
import { CardImage } from "../../components/card/CardImage"
import { CardTypeBadge } from "../../components/card/CardTypeBadge"
import { RarityBadges } from "../../components/card/RarityBadges"
import { ArtThumb } from "../../components/results/ArtThumb"
import { useResultLabels } from "../../components/results/labels"
import { cn } from "../../components/ui/cn"
import { Segmented } from "../../components/ui/Segmented"
import { type CardSummary, type ImageIndex, mergeImageIndexes } from "../../data"
import { displayName } from "../../domain/nameDisplay"
import type { Region } from "../../domain/search"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"
import { conditionClass } from "../condition-colors"
import { conditionLabel, usePriceCopy } from "../copy"
import { shopEntry, type Shops } from "../data"
import { itemLink } from "../links"
import {
  type CardQuote,
  type DeckPriceSection,
  type Lot,
  lowestPrice,
  type PrintingChoice,
  type PrintingSelection,
  type Quote,
} from "./calc"
import { fill, useDeckPriceCopy } from "./copy"
import { type DetailImages, setDeckPricePrefs } from "./prefs"

const SECTION_ORDER: readonly DeckPriceSection[] = ["leader", "main", "evolve", "side"]
const IMAGE_BATCH_SIZE = 20

/** One line's columns, shared by the header so the lines of every card line up. */
const LINE_GRID =
  "@4xl:grid @4xl:grid-cols-[minmax(9rem,1fr)_8.5rem_4.5rem_7rem_6rem] @4xl:items-center @4xl:gap-x-3"
const CARD_GRID = "@4xl:grid @4xl:grid-cols-[19rem_1fr] @4xl:gap-x-4"

interface DetailContext {
  readonly shops: Shops
  readonly shopName: (id: string) => string
  readonly sectionLabel: (section: DeckPriceSection) => string
  readonly summaryOf: (printingId: string | undefined) => CardSummary | undefined
  readonly typeLabel: (code: string) => string
  readonly images: ImageIndex | undefined
  readonly lots: ReadonlyMap<number, readonly Lot[]>
  readonly allowed: ReadonlySet<string>
  readonly rarities: ReadonlySet<string>
  readonly choices: ReadonlyMap<string, PrintingChoice>
  readonly onChoice: (key: string, choice: PrintingSelection) => void
}

function shownPrinting(row: CardQuote, choice: PrintingChoice | undefined) {
  const selected =
    typeof choice === "number"
      ? choice
      : typeof choice === "object"
        ? choice.quotas[0]?.[0]
        : undefined
  const intId = row.lines[0]?.lot.intId ?? selected ?? row.card.codeCopies.keys().next().value
  return row.card.printings.find((printing) => printing.intId === intId) ?? row.card.printings[0]
}

export function QuoteDetails({
  quote,
  imageSize,
  edition,
  context,
  actions,
}: {
  readonly quote: Quote
  readonly imageSize: DetailImages
  readonly edition: Region
  readonly context: DetailContext
  readonly actions: React.ReactNode
}) {
  const copy = useDeckPriceCopy()
  const order = (card: CardQuote) =>
    Math.min(...card.card.sections.map((section) => SECTION_ORDER.indexOf(section)))
  const rows = quote.cards.toSorted((a, b) => order(a) - order(b))
  // The search worker caps each summary request at 20 printings.
  const batches = Array.from({ length: Math.ceil(rows.length / IMAGE_BATCH_SIZE) }, (_, batch) =>
    rows.slice(batch * IMAGE_BATCH_SIZE, (batch + 1) * IMAGE_BATCH_SIZE),
  )
  return (
    <section aria-labelledby="deck-price-details" className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="deck-price-details" className="text-16 font-semibold">
          {copy.details}
        </h2>
        <div className="flex flex-wrap items-center gap-2 print:hidden">
          <Segmented
            size="sm"
            label={copy.images}
            value={imageSize}
            options={[
              { value: "none", label: copy.imagesNone },
              { value: "small", label: copy.imagesSmall },
              { value: "large", label: copy.imagesLarge },
            ]}
            onChange={(images) => {
              setDeckPricePrefs({ images })
            }}
          />
          {actions}
        </div>
      </div>
      <div className="@container flex flex-col gap-2">
        <div
          aria-hidden="true"
          className="hidden px-3 text-12 text-text-3 @4xl:grid @4xl:grid-cols-[19rem_1fr] @4xl:gap-x-4"
        >
          <span>{copy.card}</span>
          <span className={LINE_GRID}>
            <span>{copy.shop}</span>
            <span>{copy.rarity}</span>
            <span>{copy.conditions}</span>
            <span className="text-right">
              {fill(copy.lineMeta, { price: copy.unitPrice, copies: copy.copies })}
            </span>
            <span className="text-right">{copy.subtotal}</span>
          </span>
        </div>
        <ul className="flex flex-col gap-2">
          {batches.map((rows) => (
            <CardBatch
              key={rows[0]?.card.key}
              rows={rows}
              imageSize={imageSize}
              edition={edition}
              context={context}
            />
          ))}
        </ul>
      </div>
    </section>
  )
}

function CardBatch({
  rows,
  imageSize,
  edition,
  context,
}: {
  readonly rows: readonly CardQuote[]
  readonly imageSize: DetailImages
  readonly edition: Region
  readonly context: DetailContext
}) {
  const ids =
    imageSize === "none"
      ? []
      : rows.flatMap((row) => {
          const id = shownPrinting(row, context.choices.get(row.card.key))?.printingId
          return id === undefined ? [] : [id]
        })
  const recent = useRecentSummaries(ids, edition)
  const images = mergeImageIndexes([recent.images, context.images])
  return rows.map((row) => (
    <CardBlock
      key={row.card.key}
      row={row}
      imageSize={imageSize}
      context={context}
      images={images}
    />
  ))
}

function CardBlock({
  row,
  imageSize,
  context,
  images,
}: {
  readonly row: CardQuote
  readonly imageSize: DetailImages
  readonly context: DetailContext
  readonly images: ImageIndex | undefined
}) {
  const copy = useDeckPriceCopy()
  const { t: priceText, yen } = usePriceCopy()
  const prefs = usePrefs()
  const labels = useResultLabels()
  const uiLanguage = currentUiLanguage(prefs.uiLanguage)
  const card = row.card
  const printingOf = (intId: number) => card.printings.find((p) => p.intId === intId)
  const codeIds = [...card.codeCopies.keys()]
  const choice = context.choices.get(card.key) ?? "code"
  const shown = shownPrinting(row, choice)
  const summary = context.summaryOf(shown?.printingId)
  const name = summary
    ? displayName(summary.name, uiLanguage, prefs.nameDisplay).primary
    : { text: card.name, lang: "ja" as const }
  const selectValue = typeof choice === "object" ? "premium" : String(choice)
  const codeNos = codeIds.map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const blockedNos = row.blockedFrom.map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const replacedNos = row.replacedFrom.map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const frame =
    row.missing > 0
      ? cn("border-2 border-danger", row.replaced > 0 && "ring-2 ring-info")
      : row.replaced > 0
        ? "border-2 border-info"
        : "border border-border"

  return (
    <li className={cn("break-inside-avoid rounded-card bg-surface-1 p-3", frame, CARD_GRID)}>
      <div className="flex min-w-0 gap-3">
        {summary && imageSize === "small" && (
          <ArtThumb
            summary={summary}
            name={name}
            images={images}
            art={images?.artImage?.(summary.printingId, summary.faceId)}
            labels={labels}
          />
        )}
        {summary && imageSize === "large" && (
          <CardImage
            summary={summary}
            name={name}
            images={images}
            alt="redundant"
            size="large"
            className="w-28 shrink-0 self-start"
          />
        )}
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span lang={summary && name.lang} className="font-semibold">
              {name.text}
            </span>
            <span className="text-12 text-text-3 tabular-nums">{shown?.cardNo}</span>
            {summary && <RarityBadges {...summary} />}
            {summary?.typeCode && (
              <CardTypeBadge
                code={summary.typeCode}
                label={context.typeLabel(summary.typeCode)}
                fallback={summary.typeCode !== "leader"}
              />
            )}
          </span>
          <span className="text-12 text-text-3">
            {fill(copy.cardMeta, {
              section: card.sections.map(context.sectionLabel).join(" / "),
              copies: row.copies,
            })}
          </span>
          {card.printings.length > 0 && (
            <select
              aria-label={copy.printing + " · " + card.name}
              value={selectValue}
              onChange={(event) => {
                const value = event.target.value
                const next =
                  value === "code" || value === "any" || value === "premium" ? value : Number(value)
                context.onChoice(card.key, next)
              }}
              className="h-9 w-full max-w-80 rounded-control border border-border bg-surface-1 px-2 text-13 print:hidden"
            >
              <option value="code">{fill(copy.choiceCode, { cardNo: codeNos })}</option>
              <option value="any">{copy.choiceAny}</option>
              <option value="premium">{copy.choicePremium}</option>
              {card.printings.map((p) => {
                const outside = !context.rarities.has(p.rarityToken)
                const price = lowestPrice(context.lots.get(p.intId), context.allowed)
                return (
                  <option key={p.intId} value={String(p.intId)} disabled={outside}>
                    {fill(copy.choicePrinting, {
                      cardNo: p.cardNo,
                      rarity: p.rarity,
                      price: outside
                        ? copy.outsideOption
                        : price === undefined
                          ? copy.noOffer
                          : fill(copy.fromPrice, { price: yen(price) }),
                    })}
                  </option>
                )
              })}
            </select>
          )}
          {row.replaced > 0 && (
            <span className="text-12 font-semibold text-info">
              {fill(copy.replacedNote, { cardNo: replacedNos })}
            </span>
          )}
        </div>
      </div>

      <div className="mt-2 flex flex-col divide-y divide-border @4xl:mt-0">
        {row.lines.map(({ lot, copies }) => {
          const printing = printingOf(lot.intId)
          const lineSummary = context.summaryOf(printing?.printingId)
          const shop = shopEntry(context.shops, lot.shop)
          const href = shop ? itemLink(lot.itemId, shop, printing?.cardNo ?? "") : undefined
          const shopLabel = context.shopName(lot.shop)
          return (
            <div
              key={lot.listingId}
              className={cn(
                "flex flex-wrap items-center gap-x-3 gap-y-1 py-1.5 text-13",
                LINE_GRID,
              )}
            >
              <span className="min-w-0 flex-1 @4xl:flex-none">
                {href ? (
                  <a
                    href={href}
                    target="_blank"
                    rel="noopener noreferrer"
                    aria-label={fill(copy.visit, { shop: shopLabel })}
                    className="inline-flex items-center gap-1 font-medium text-accent-text hover:underline"
                  >
                    {shopLabel}
                    <ExternalLink aria-hidden="true" className="size-3.5 shrink-0" />
                  </a>
                ) : (
                  <span className="font-medium">{shopLabel}</span>
                )}
                <span className="block text-12 text-text-3 tabular-nums">
                  {printing?.cardNo}
                  {lot.stockAtLeast && " · " + copy.stockAtLeast}
                  {lot.stockUnknown && " · " + copy.stockUnknown}
                </span>
              </span>
              <span className="flex items-center">
                {lineSummary ? <RarityBadges {...lineSummary} /> : printing?.rarity}
              </span>
              <span>
                <span
                  className={cn(
                    "inline-block rounded-pill px-2 py-0.5 text-11 font-semibold",
                    conditionClass(lot.condition),
                  )}
                >
                  {conditionLabel(lot.condition, priceText)}
                </span>
              </span>
              <span className="ml-auto text-right text-12 text-text-2 tabular-nums @4xl:ml-0 @4xl:text-13">
                {fill(copy.lineMeta, { price: yen(lot.price), copies })}
              </span>
              <span className="w-20 text-right font-semibold tabular-nums @4xl:w-auto">
                {yen(lot.price * copies)}
              </span>
            </div>
          )
        })}
        {row.missing > 0 && (
          <p className="py-1.5 text-13 font-semibold text-danger">
            {row.blocked > 0
              ? fill(copy.blockedNote, { cardNo: blockedNos })
              : row.noPrice
                ? copy.noPrice
                : fill(copy.short, { copies: row.missing })}
          </p>
        )}
      </div>
    </li>
  )
}
