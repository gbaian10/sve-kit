import {
  DAY_MS,
  type Offer,
  type PriceIndex,
  type PriceSeries,
  shopEntry,
  type Shops,
} from "./data"

const JST_OFFSET_MS = 9 * 60 * 60 * 1000

export function japanDays(now: number, count: number): string[] {
  const today = Math.floor((now + JST_OFFSET_MS) / DAY_MS)
  return Array.from({ length: count }, (_, i) =>
    new Date((today - count + 1 + i) * DAY_MS).toISOString().slice(0, 10),
  )
}

export function historyMonths(days: readonly string[]): string[] {
  return [...new Set(days.map((day) => day.slice(0, 7)))]
}

export function shownShops(index: PriceIndex, shops: Shops): string[] {
  return Object.keys(shops).filter((shop) => {
    const state = shopEntry(index.shop_status, shop)
    return state !== undefined && state.status !== "withdrawn"
  })
}

function offerStaleAt(offer: Offer, index: PriceIndex): number {
  const confirmed = Date.parse(offer.confirmed_at ?? "")
  const threshold = shopEntry(index.shop_status, offer.shop)?.stale_after_hours
  if (!Number.isFinite(confirmed) || threshold === undefined) return -Infinity
  return Math.floor(confirmed + threshold * 3_600_000) + 1
}

export function offerStale(offer: Offer, now: number, index: PriceIndex): boolean {
  return now >= offerStaleAt(offer, index)
}

export function nextOfferStaleAt(
  offers: readonly Offer[],
  now: number,
  index: PriceIndex | undefined,
): number {
  let next = Infinity
  if (index === undefined) return next
  for (const offer of offers) {
    const staleAt = offerStaleAt(offer, index)
    if (staleAt > now) next = Math.min(next, staleAt)
  }
  return next
}

export function lowestOffer(
  offers: readonly Offer[],
  condition: string,
  now: number,
  index: PriceIndex,
): Offer | undefined {
  let best: Offer | undefined
  for (const offer of offers) {
    if (
      offer.variant === "" &&
      offer.condition_group === condition &&
      offer.available &&
      offer.price !== null &&
      !offerStale(offer, now, index) &&
      offer.price < (best?.price ?? Infinity)
    ) {
      best = offer
    }
  }
  return best
}

export function conditionGroups(
  offers: readonly Offer[],
  series: readonly PriceSeries[],
): string[] {
  const unique = new Set(
    [...offers, ...series]
      .filter((row) => row.variant !== undefined)
      .map((row) => row.condition_group),
  )
  const known = ["a", "a-", "b", "c", "d"].filter((id) => unique.delete(id))
  const unknown = unique.delete("unknown")
  return [...known, ...[...unique].sort(), ...(unknown ? ["unknown"] : [])]
}

export function chartPrices(
  series: readonly PriceSeries[],
  days: readonly string[],
  condition: string,
  visible: ReadonlySet<string>,
) {
  const positions = new Map(days.map((day, i) => [Date.parse(day) / DAY_MS, i]))
  const bySeries = new Map<
    string,
    { id: string; shop: string; native: string | undefined; values: (number | null)[] }
  >()
  for (const line of series) {
    if (line.variant !== "" || line.condition_group !== condition || !visible.has(line.shop))
      continue
    const native = condition === "unknown" ? line.condition_native : undefined
    const id = JSON.stringify([line.shop, native])
    let trace = bySeries.get(id)
    if (trace === undefined) {
      trace = {
        id,
        shop: line.shop,
        native,
        values: Array.from({ length: days.length }, () => null),
      }
      bySeries.set(id, trace)
    }
    const start = Date.parse(line.first_day) / DAY_MS
    for (const [offset, price] of line.low_in_stock.entries()) {
      const position = positions.get(start + offset)
      if (position !== undefined) trace.values[position] = price
    }
  }
  const traces = [...bySeries.values()]
  const lowest = days.map((_, index) => {
    const prices = traces.flatMap(({ values }) => values[index] ?? [])
    return prices.length === 0 ? null : Math.min(...prices)
  })
  return { traces, lowest }
}
