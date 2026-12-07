import { ExternalLink, RotateCcw, Sparkles, Trash2 } from "lucide-react"

import { useRecentSummaries } from "../../app/snapshot"
import { CardImage } from "../../components/card/CardImage"
import { CardTypeBadge } from "../../components/card/CardTypeBadge"
import { ArtThumb } from "../../components/results/ArtThumb"
import { useResultLabels } from "../../components/results/labels"
import { prBadgeVisual, rarityBadgeVisual } from "../../components/search/rarityVisuals"
import { Badge } from "../../components/ui/Badge"
import { Button } from "../../components/ui/Button"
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
  conditionAccepted,
  conditionGrade,
  copiesOf,
  type DeckPriceCard,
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

// These tracks must fit inside the @4xl container after the card column, gap and padding.
const LINE_GRID =
  "@4xl:grid @4xl:grid-cols-[minmax(6rem,1fr)_5rem_4rem_7rem_5.5rem] @4xl:items-center @4xl:gap-x-3"
const CARD_GRID = "@4xl:grid @4xl:grid-cols-[22rem_minmax(0,1fr)] @4xl:gap-x-4"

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
  readonly accepted: ReadonlySet<string>
  readonly extraGrades: ReadonlyMap<string, ReadonlySet<string>>
  readonly lowerGrades: ReadonlyMap<string, Lot>
  readonly onUseGrade: (key: string, grade: string) => void
  readonly onUndoGrade: (key: string) => void
  /** Card keys in the deck code's order, so a set-aside card keeps its place. */
  readonly cardOrder: readonly string[]
  readonly excluded: readonly DeckPriceCard[]
  readonly onExclude: (key: string) => void
  readonly onRestore: (key: string) => void
  readonly onDelete: (key: string) => void
}

type Item =
  | { readonly kind: "quoted"; readonly row: CardQuote }
  | { readonly kind: "excluded"; readonly card: DeckPriceCard }

const itemCard = (item: Item) => (item.kind === "quoted" ? item.row.card : item.card)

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
  const order = (item: Item) =>
    Math.min(...itemCard(item).sections.map((section) => SECTION_ORDER.indexOf(section)))
  const rows = [
    ...quote.cards.map((row): Item => ({ kind: "quoted", row })),
    ...context.excluded.map((card): Item => ({ kind: "excluded", card })),
  ].toSorted(
    (a, b) =>
      order(a) - order(b) ||
      context.cardOrder.indexOf(itemCard(a).key) - context.cardOrder.indexOf(itemCard(b).key),
  )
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
        <div aria-hidden="true" className={cn("hidden px-3 text-12 text-text-3", CARD_GRID)}>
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
              key={rows[0] && itemCard(rows[0]).key}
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
  readonly rows: readonly Item[]
  readonly imageSize: DetailImages
  readonly edition: Region
  readonly context: DetailContext
}) {
  const ids =
    imageSize === "none"
      ? []
      : rows.flatMap((item) => {
          const id = itemPrinting(item, context)?.printingId
          return id === undefined ? [] : [id]
        })
  const recent = useRecentSummaries(ids, edition)
  const images = mergeImageIndexes([recent.images, context.images])
  return rows.map((item) => (
    <CardBlock
      key={itemCard(item).key}
      item={item}
      imageSize={imageSize}
      context={context}
      images={images}
    />
  ))
}

function itemPrinting(item: Item, context: DetailContext) {
  if (item.kind === "quoted") return shownPrinting(item.row, context.choices.get(item.row.card.key))
  const intId = item.card.codeCopies.keys().next().value
  return item.card.printings.find((p) => p.intId === intId) ?? item.card.printings[0]
}

function RarityMark({
  summary,
  fallback,
}: {
  readonly summary: CardSummary | undefined
  readonly fallback: string
}) {
  const copy = useDeckPriceCopy()
  if (summary === undefined) return fallback ? <span className="text-12">{fallback}</span> : null
  const label = fallback || summary.rarity?.original.text || summary.rarityCode || ""
  const badge =
    rarityBadgeVisual(
      {
        rarityCode: summary.rarityCode ?? null,
        region: summary.region,
        rarityBadge: summary.rarityBadge ?? null,
      },
      label,
    ) ?? (summary.rarityCode === "pr" ? prBadgeVisual(label) : undefined)
  return (
    <span className="inline-flex items-center gap-1">
      {badge ?? (label && label !== "-" ? <span className="text-12">{label}</span> : null)}
      {summary.premium === true && (
        <Sparkles role="img" aria-label={copy.premium} className="size-3.5 text-text-2" />
      )}
    </span>
  )
}

function TypeMark({
  summary,
  typeLabel,
}: {
  readonly summary: CardSummary | undefined
  readonly typeLabel: (code: string) => string
}) {
  const copy = useDeckPriceCopy()
  const code = summary?.typeCode
  if (!code) return null
  if (code === "leader")
    return (
      <span
        title={typeLabel(code)}
        className="inline-flex h-4 items-center rounded-badge border border-border-strong bg-surface-3 px-1.5 text-11 font-bold text-text-1"
      >
        {copy.leaderTag}
      </span>
    )
  return <CardTypeBadge code={code} label={typeLabel(code)} fallback />
}

function CardBlock({
  item,
  imageSize,
  context,
  images,
}: {
  readonly item: Item
  readonly imageSize: DetailImages
  readonly context: DetailContext
  readonly images: ImageIndex | undefined
}) {
  const copy = useDeckPriceCopy()
  const { t: priceText, yen } = usePriceCopy()
  const prefs = usePrefs()
  const labels = useResultLabels()
  const uiLanguage = currentUiLanguage(prefs.uiLanguage)
  const card = itemCard(item)
  const row = item.kind === "quoted" ? item.row : undefined
  const printingOf = (intId: number) => card.printings.find((p) => p.intId === intId)
  const codeIds = [...card.codeCopies.keys()]
  const choice = context.choices.get(card.key) ?? "code"
  const shown = itemPrinting(item, context)
  const summary = context.summaryOf(shown?.printingId)
  const name = summary
    ? displayName(summary.name, uiLanguage, prefs.nameDisplay).primary
    : { text: card.name, lang: "ja" as const }
  const selectValue = typeof choice === "object" ? "premium" : String(choice)
  const codeNos = codeIds.map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const blockedNos = (row?.blockedFrom ?? []).map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const replacedNos = (row?.replacedFrom ?? []).map((id) => printingOf(id)?.cardNo ?? "").join(", ")
  const lower = context.lowerGrades.get(card.key)
  const lowerLines = (row?.lines ?? []).filter(
    (line) => !conditionAccepted(context.accepted, line.lot.condition),
  )
  const missing = row?.missing ?? 0
  const replaced = row?.replaced ?? 0
  const extra = context.extraGrades.get(card.key)
  const shortage = missing > 0 && (lower === undefined || (row?.lines.length ?? 0) > 0)
  const frame =
    row === undefined
      ? "border border-dashed border-border-strong bg-surface-2"
      : shortage
        ? cn(
            "border-2 border-danger",
            replaced > 0 ? "ring-2 ring-warning" : lowerLines.length > 0 && "ring-2 ring-info",
          )
        : replaced > 0
          ? "border-2 border-warning"
          : lower !== undefined || lowerLines.length > 0
            ? "border-2 border-info"
            : "border border-border"
  const copies = row?.copies ?? copiesOf(card)
  // An excluded card fades and loses its colours; its buttons and note stay at full strength.
  const dim = row === undefined && "opacity-40 grayscale"
  const printingPrice = (printing: (typeof card.printings)[number]) => {
    if (!context.rarities.has(printing.rarityToken)) return copy.outsideOption
    const price = lowestPrice(context.lots.get(printing.intId), context.allowed)
    return price === undefined ? copy.noOffer : fill(copy.fromPrice, { price: yen(price) })
  }
  const chosenPrinting =
    row !== undefined && typeof choice === "number" ? printingOf(choice) : undefined

  return (
    <li className={cn("break-inside-avoid rounded-card bg-surface-1 p-3", frame, CARD_GRID)}>
      <div className="flex min-w-0 gap-3">
        {summary && imageSize === "small" && (
          <div className={cn("shrink-0 self-start", dim)}>
            <ArtThumb
              summary={summary}
              name={name}
              images={images}
              art={images?.artImage?.(summary.printingId, summary.faceId)}
              labels={labels}
            />
          </div>
        )}
        {summary && imageSize === "large" && (
          <CardImage
            summary={summary}
            name={name}
            images={images}
            alt="redundant"
            size="large"
            className={cn("w-28 shrink-0 self-start", dim)}
          />
        )}
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <span className={cn("flex min-w-0 flex-col gap-1", dim)}>
            <span
              lang={summary && name.lang}
              className={cn("font-semibold", row === undefined && "line-through")}
            >
              {name.text}
            </span>
            <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-12 text-text-3 tabular-nums">
              {shown?.cardNo}
              <RarityMark summary={summary} fallback={shown?.rarity ?? ""} />
              <TypeMark summary={summary} typeLabel={context.typeLabel} />
              {replaced > 0 && <Badge tone="warning">{copy.replacedTag}</Badge>}
            </span>
          </span>
          <span className={cn("text-12 text-text-3", dim)}>
            {fill(copy.cardMeta, {
              section: card.sections.map(context.sectionLabel).join(" / "),
              copies,
            })}
          </span>
          <div className="flex items-center gap-2">
            {row !== undefined && card.printings.length > 0 && (
              <select
                aria-label={copy.printing + " · " + card.name}
                value={selectValue}
                onChange={(event) => {
                  const value = event.target.value
                  const next =
                    value === "code" || value === "any" || value === "premium"
                      ? value
                      : Number(value)
                  context.onChoice(card.key, next)
                }}
                className="h-9 min-w-0 flex-1 rounded-control border border-border bg-surface-1 px-2 text-13 print:hidden"
              >
                <option value="code">{fill(copy.choiceCode, { cardNo: codeNos })}</option>
                <option value="any">{copy.choiceAny}</option>
                <option value="premium">{copy.choicePremium}</option>
                {card.printings.map((p) => (
                  <option
                    key={p.intId}
                    value={String(p.intId)}
                    disabled={!context.rarities.has(p.rarityToken)}
                  >
                    {/* A closed select shows one line, so the chosen printing's price moves below it. */}
                    {p.intId === choice
                      ? fill(copy.choicePrintingShort, { cardNo: p.cardNo, rarity: p.rarity })
                      : fill(copy.choicePrinting, {
                          cardNo: p.cardNo,
                          rarity: p.rarity,
                          price: printingPrice(p),
                        })}
                  </option>
                ))}
              </select>
            )}
            <span className="ml-auto flex shrink-0 gap-1 print:hidden">
              {row === undefined ? (
                <>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => {
                      context.onRestore(card.key)
                    }}
                  >
                    <RotateCcw aria-hidden="true" className="size-4" />
                    {copy.restore}
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    onClick={() => {
                      context.onDelete(card.key)
                    }}
                  >
                    <Trash2 aria-hidden="true" className="size-4" />
                    {copy.delete}
                  </Button>
                </>
              ) : (
                <Button
                  size="sm"
                  variant="ghost"
                  aria-label={copy.exclude + " · " + card.name}
                  onClick={() => {
                    context.onExclude(card.key)
                  }}
                >
                  <Trash2 aria-hidden="true" className="size-4" />
                  {copy.exclude}
                </Button>
              )}
            </span>
          </div>
          {chosenPrinting !== undefined && (
            <span className="text-13 text-text-2 tabular-nums">
              {fill(copy.printingPrice, { price: printingPrice(chosenPrinting) })}
            </span>
          )}
          {replaced > 0 && (
            <span className="text-12 font-semibold text-warning">
              {fill(copy.replacedNote, { cardNo: replacedNos })}
            </span>
          )}
        </div>
      </div>

      <div className="mt-2 flex flex-col divide-y divide-border @4xl:mt-0">
        {row === undefined && (
          <p className="py-1.5 text-13 font-semibold text-text-2">{copy.excludedNote}</p>
        )}
        {(row?.lines ?? []).map(({ lot, copies }) => {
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
              <span className="min-w-0 basis-full @lg:flex-1 @lg:basis-auto @4xl:flex-none">
                {href ? (
                  <a
                    href={href}
                    target="_blank"
                    rel="noopener noreferrer"
                    aria-label={fill(copy.visit, { shop: shopLabel })}
                    className="inline-flex items-center gap-1 font-medium wrap-anywhere text-accent-text hover:underline"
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
                <RarityMark summary={lineSummary} fallback={printing?.rarity ?? ""} />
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
              <span className="ml-auto text-right text-14 whitespace-nowrap text-text-1 tabular-nums @4xl:ml-0">
                {fill(copy.lineMeta, { price: yen(lot.price), copies })}
              </span>
              <span className="w-24 text-right text-16 font-bold whitespace-nowrap tabular-nums @4xl:w-auto">
                {yen(lot.price * copies)}
              </span>
            </div>
          )
        })}
        {row !== undefined && extra !== undefined && (
          <div className="flex flex-wrap items-center gap-2 py-1.5 text-13 font-semibold text-info">
            {fill(lowerLines.length > 0 ? copy.lowerGradeUsed : copy.extraGradeAllowed, {
              grade: [...extra]
                .map((grade) =>
                  grade === "graded" ? copy.graded : conditionLabel(grade, priceText),
                )
                .join(copy.listSeparator),
            })}
            <Button
              size="sm"
              variant="ghost"
              className="print:hidden"
              onClick={() => {
                context.onUndoGrade(card.key)
              }}
            >
              {copy.undoLowerGrade}
            </Button>
          </div>
        )}
        {missing > 0 && (
          <div className="flex flex-col gap-1.5 py-1.5 text-13">
            <p className={cn("font-semibold", shortage ? "text-danger" : "text-info")}>
              {(row?.blocked ?? 0) > 0
                ? fill(copy.blockedNote, { cardNo: blockedNos })
                : row?.noPrice
                  ? copy.noPrice
                  : fill(copy.short, { copies: missing })}
            </p>
            {lower !== undefined && (
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-text-2">
                  {fill(copy.lowerGrade, {
                    shop: context.shopName(lower.shop),
                    grade: conditionLabel(lower.condition, priceText),
                    price: yen(lower.price),
                  })}
                </span>
                <Button
                  size="sm"
                  className="print:hidden"
                  onClick={() => {
                    context.onUseGrade(card.key, conditionGrade(lower.condition))
                  }}
                >
                  {copy.useLowerGrade}
                </Button>
              </div>
            )}
          </div>
        )}
      </div>
    </li>
  )
}
