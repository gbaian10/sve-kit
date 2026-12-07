import { cn } from "../../components/ui/cn"
import { usePriceCopy } from "../copy"
import type { PrintingPreset, Quote } from "./calc"
import { fill, useDeckPriceCopy } from "./copy"

export function QuoteSummary({
  quote,
  lowerCopies,
  shopName,
}: {
  readonly quote: Quote
  /** Copies bought in a grade the filters do not accept, allowed card by card. */
  readonly lowerCopies: number
  readonly shopName: (id: string) => string
}) {
  const copy = useDeckPriceCopy()
  const { yen } = usePriceCopy()
  return (
    <section
      aria-label={copy.total}
      className="flex flex-col gap-3 rounded-card border border-border bg-surface-1 p-4 md:flex-row md:items-start md:justify-between"
    >
      <div className="flex flex-col gap-1">
        <span className="text-12 text-text-3">{copy.total}</span>
        <span className="text-24 font-bold tabular-nums">{yen(quote.total)}</span>
        {quote.shippingTotal > 0 && (
          <span className="text-12 text-text-2 tabular-nums">
            {fill(copy.breakdown, {
              cards: yen(quote.cardsTotal),
              shipping: yen(quote.shippingTotal),
            })}
          </span>
        )}
        <div className="flex flex-wrap gap-2 pt-1">
          {quote.missingCopies > 0 && (
            <span className="rounded-button border-2 border-danger px-2 py-0.5 text-13 font-semibold text-danger">
              {fill(copy.missingFlag, { copies: quote.missingCopies })}
            </span>
          )}
          {quote.replacedCopies > 0 && (
            <span className="rounded-button border-2 border-warning px-2 py-0.5 text-13 font-semibold text-warning">
              {fill(copy.replacedFlag, { copies: quote.replacedCopies })}
            </span>
          )}
          {lowerCopies > 0 && (
            <span className="rounded-button border-2 border-info px-2 py-0.5 text-13 font-semibold text-info">
              {fill(copy.lowerFlag, { copies: lowerCopies })}
            </span>
          )}
          {quote.missingCopies === 0 && quote.replacedCopies === 0 && lowerCopies === 0 && (
            <span className="text-13 text-text-2">{copy.complete}</span>
          )}
        </div>
        {!quote.exact && <span className="text-12 text-text-3">{copy.approximate}</span>}
      </div>
      <div className="flex min-w-0 flex-col gap-1 md:min-w-72">
        <span className="text-12 text-text-3">{copy.usedShops}</span>
        <ul className="flex flex-col gap-1 text-13">
          {quote.shops.map((shop) => (
            <li key={shop.shop} className="flex justify-between gap-4">
              <span className="truncate">{shopName(shop.shop)}</span>
              <span className="shrink-0 text-right text-text-2 tabular-nums">
                {fill(copy.shopLine, { copies: shop.copies, cards: yen(shop.total) })}
                {shop.shipping > 0 && (
                  <span className="block text-12 text-text-3">
                    {fill(copy.shopShipping, { fee: yen(shop.shipping) })}
                  </span>
                )}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

export interface CompareRow {
  readonly name: PrintingPreset | "custom"
  readonly limited: Quote
  readonly chosen: Quote
}

export function PresetCompare({
  rows,
  current,
  maxShops,
}: {
  readonly rows: readonly CompareRow[]
  readonly current: PrintingPreset | "custom"
  readonly maxShops: string
}) {
  const copy = useDeckPriceCopy()
  const { yen } = usePriceCopy()
  const label = {
    code: copy.presetCode,
    budget: copy.presetBudget,
    premium: copy.presetPremium,
    custom: copy.current,
  }
  return (
    <section aria-labelledby="deck-price-compare" className="flex flex-col gap-2">
      <h2 id="deck-price-compare" className="text-16 font-semibold">
        {copy.compare}
      </h2>
      <div className="overflow-x-auto rounded-card border border-border">
        <table className="w-full text-13">
          <thead>
            <tr className="bg-surface-2 text-left text-12 text-text-3">
              <th scope="col" className="px-3 py-2 font-normal">
                {copy.printings}
              </th>
              <th scope="col" className="px-3 py-2 text-right font-normal">
                {fill(copy.colLimited, { n: maxShops })}
              </th>
              <th scope="col" className="px-3 py-2 text-right font-normal">
                {copy.colChosen}
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr
                key={row.name}
                className={cn("border-t border-border", row.name === current && "font-semibold")}
              >
                <th scope="row" className="px-3 py-2 text-left font-medium whitespace-nowrap">
                  {label[row.name]}
                </th>
                {[row.limited, row.chosen].map((value, i) => (
                  <td key={i} className="px-3 py-2 text-right tabular-nums">
                    {yen(value.total)}
                    {!value.exact && (
                      <span className="block text-12 text-text-3">{copy.approximate}</span>
                    )}
                    {value.missingCopies > 0 && (
                      <span className="block text-12 text-danger">
                        {fill(copy.shortBy, { copies: value.missingCopies })}
                      </span>
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  )
}

export function MissingList({ quote }: { readonly quote: Quote }) {
  const copy = useDeckPriceCopy()
  const missing = quote.cards.filter((card) => card.missing > 0)
  if (missing.length === 0) return null
  return (
    <section aria-labelledby="deck-price-missing" className="flex flex-col gap-2">
      <h2 id="deck-price-missing" className="text-16 font-semibold text-danger">
        {copy.missingTitle}
      </h2>
      <ul className="flex flex-col gap-1 rounded-card border-2 border-danger bg-surface-1 p-3 text-13">
        {missing.map((card) => {
          const blocked = card.blockedFrom
            .map((id) => card.card.printings.find((p) => p.intId === id)?.cardNo ?? "")
            .join(", ")
          return (
            <li key={card.card.key} className="flex flex-wrap gap-x-2">
              <span className="font-medium">{card.card.name}</span>
              <span className="tabular-nums">{fill(copy.times, { copies: card.missing })}</span>
              <span className="text-text-3">
                {card.blocked > 0
                  ? fill(copy.blockedNote, { cardNo: blocked })
                  : card.noPrice
                    ? copy.noPrice
                    : fill(copy.short, { copies: card.missing })}
              </span>
            </li>
          )
        })}
      </ul>
    </section>
  )
}
