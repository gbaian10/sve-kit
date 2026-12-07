import type { Offer } from "../data"

export type DeckPriceSection = "leader" | "main" | "evolve" | "side"

interface DeckPricePrinting {
  readonly intId: number
  /** The snapshot's printing id, for showing the printing; the calculation never reads it. */
  readonly printingId?: string
  readonly cardNo: string
  /** The rarity as shown. */
  readonly rarity: string
  /** The rarity filter token (ladder code, `premium`, `pr` or `unrated`). */
  readonly rarityToken: string
}

/** One card of the deck as priced: every printing of it may be bought, the code names some. */
export interface DeckPriceCard {
  readonly key: string
  readonly name: string
  readonly sections: readonly DeckPriceSection[]
  /** Copies per printing the deck code names. */
  readonly codeCopies: ReadonlyMap<number, number>
  readonly printings: readonly DeckPricePrinting[]
}

/** A buyable lot: one shop's listing of one printing at one price, with the copies it covers. */
export interface Lot {
  readonly intId: number
  readonly shop: string
  readonly price: number
  readonly stock: number
  /** The listing states no count; the stock above is an assumption. */
  readonly stockUnknown: boolean
  /** The listing states a lower bound ("11+"); the stock above is that bound. */
  readonly stockAtLeast: boolean
  readonly listingId: number
  readonly condition: string
  /** The shop's own product id, for a link to its product page. */
  readonly itemId: string | null
}

/** Every condition grade in the card page's order; graded copies count as one grade here. */
export const CONDITION_GRADES = ["a", "a-", "b", "c", "d", "graded", "unknown"] as const

/** Whether a listing's condition is among the accepted grades. */
export function conditionAccepted(accepted: ReadonlySet<string>, condition: string): boolean {
  return accepted.has(condition.startsWith("graded:") ? "graded" : condition)
}

/** Every buyable lot of a printing, whatever its condition; the accepted grades are applied later. */
export function lotsOf(
  intId: number,
  offers: readonly Offer[],
  isStale: (offer: Offer) => boolean,
): Lot[] {
  const lots: Lot[] = []
  for (const offer of offers) {
    if (offer.variant !== "" || !offer.available || offer.price === null || isStale(offer)) continue
    const unknown = offer.stock === null || offer.stock_precision === "none"
    const stock = unknown ? 1 : offer.stock
    if (stock <= 0) continue
    lots.push({
      intId,
      shop: offer.shop,
      price: offer.price,
      stock,
      stockUnknown: unknown,
      stockAtLeast: !unknown && offer.stock_precision === "lower_bound",
      listingId: offer.listing_id,
      condition: offer.condition_group,
      itemId: offer.item_id ?? null,
    })
  }
  return lots
}

export type PrintingSelection = "code" | "any" | number | "premium"

export type PrintingChoice =
  | Exclude<PrintingSelection, "premium">
  | { readonly quotas: readonly (readonly [intId: number, copies: number])[] }

export type PrintingPreset = "code" | "budget" | "premium"

/** What happens to a code printing outside the accepted rarities. */
type OutsideRarity = "missing" | "replace"

export type ShopMode =
  | { readonly kind: "cheapest"; readonly maxShops: number }
  | { readonly kind: "chosen"; readonly shops: readonly string[] }

export interface QuoteInput {
  readonly cards: readonly DeckPriceCard[]
  readonly lots: ReadonlyMap<number, readonly Lot[]>
  readonly choices: ReadonlyMap<string, PrintingChoice>
  /** Shops the reader allows; a lot elsewhere is never used. */
  readonly shops: readonly string[]
  /** Rarity tokens the reader accepts; a printing outside them is never bought. */
  readonly rarities: ReadonlySet<string>
  readonly outsideRarity: OutsideRarity
  /** Shipping per shop, added once for every shop the quote buys from; absent means 0. */
  readonly shipping: ReadonlyMap<string, number>
  readonly mode: ShopMode
}

interface QuoteLine {
  readonly lot: Lot
  readonly copies: number
}

export interface CardQuote {
  readonly card: DeckPriceCard
  readonly lines: readonly QuoteLine[]
  readonly copies: number
  /** Copies not bought, for whatever reason; never in the total. */
  readonly missing: number
  /** Copies whose code printing is outside the accepted rarities and left out. */
  readonly blocked: number
  readonly blockedFrom: readonly number[]
  /** Code printings outside the accepted rarities that other printings stand in for. */
  readonly replacedFrom: readonly number[]
  readonly replaced: number
  /** No allowed shop lists any wanted printing at all, whatever the shop limit. */
  readonly noPrice: boolean
  readonly subtotal: number
}

interface ShopTotal {
  readonly shop: string
  readonly total: number
  readonly copies: number
  readonly shipping: number
}

export interface Quote {
  readonly cards: readonly CardQuote[]
  /** Cards plus shipping. */
  readonly total: number
  readonly cardsTotal: number
  readonly shippingTotal: number
  readonly missingCopies: number
  readonly blockedCopies: number
  readonly replacedCopies: number
  /** Shops the quote buys from, with what each one costs. */
  readonly shops: readonly ShopTotal[]
  /** The shop set was searched exhaustively; false means the best one found by local search. */
  readonly exact: boolean
}

const EXACT_SET_LIMIT = 20_000

interface Group {
  readonly copies: number
  readonly lots: readonly Lot[]
  readonly blockedFrom?: number
  readonly replacedFrom?: number
}

interface Demand {
  readonly card: DeckPriceCard
  readonly groups: readonly Group[]
}

function acceptedPrintings(
  card: DeckPriceCard,
  rarities: ReadonlySet<string>,
): DeckPricePrinting[] {
  return card.printings.filter((printing) => rarities.has(printing.rarityToken))
}

export function copiesOf(card: DeckPriceCard): number {
  return [...card.codeCopies.values()].reduce((sum, count) => sum + count, 0)
}

const byPrice = (a: Lot, b: Lot) => a.price - b.price || a.listingId - b.listingId

function demandOf(
  card: DeckPriceCard,
  choice: PrintingChoice,
  input: QuoteInput,
  allowed: ReadonlySet<string>,
): Demand {
  const copies = copiesOf(card)
  const accepted = acceptedPrintings(card, input.rarities).map((printing) => printing.intId)
  const allowedLots = (id: number) =>
    (input.lots.get(id) ?? []).filter((lot) => allowed.has(lot.shop))
  const sorted = (ids: readonly number[]) => ids.flatMap(allowedLots).toSorted(byPrice)
  if (choice === "code") {
    const groups = [...card.codeCopies].map(([intId, count]): Group => {
      if (accepted.includes(intId)) return { copies: count, lots: sorted([intId]) }
      if (!card.printings.some((printing) => printing.intId === intId))
        return { copies: count, lots: [] }
      return input.outsideRarity === "replace"
        ? { copies: count, lots: sorted(accepted), replacedFrom: intId }
        : { copies: count, lots: [], blockedFrom: intId }
    })
    // Flexible replacements can only spend stock left after filling the coded printings.
    return {
      card,
      groups: groups.toSorted(
        (a, b) => Number(a.replacedFrom !== undefined) - Number(b.replacedFrom !== undefined),
      ),
    }
  }
  if (typeof choice === "object") {
    // Each printing buys its own share; a share the chosen shops cannot fill shows as missing
    // instead of quietly becoming a cheaper printing.
    if (choice.quotas.length === 0) return { card, groups: [{ copies, lots: [] }] }
    return {
      card,
      groups: choice.quotas.map(([intId, count]) => ({
        copies: count,
        lots: accepted.includes(intId) ? sorted([intId]) : [],
      })),
    }
  }
  const ids = choice === "any" ? accepted : accepted.includes(choice) ? [choice] : []
  return { card, groups: [{ copies, lots: sorted(ids) }] }
}

interface Fill {
  readonly missing: number
  /** Cards plus the shipping of the shops actually used. */
  readonly cost: number
}

function fillDemand(
  demand: Demand,
  includes: (shop: string) => boolean,
  buy: (lot: Lot, copies: number, group: Group) => void,
): number {
  const remaining = demand.groups.length > 1 ? new Map<Lot, number>() : undefined
  let missing = 0
  for (const group of demand.groups) {
    let left = group.copies
    for (const lot of group.lots) {
      if (left === 0) break
      if (!includes(lot.shop)) continue
      const stock = remaining?.get(lot) ?? lot.stock
      if (stock === 0) continue
      const take = Math.min(left, stock)
      left -= take
      remaining?.set(lot, stock - take)
      buy(lot, take, group)
    }
    missing += left
  }
  return missing
}

function fill(
  demands: readonly Demand[],
  index: ReadonlyMap<string, bigint>,
  shipping: readonly number[],
  mask: bigint,
): Fill {
  let cost = 0
  let missing = 0
  let used = 0n
  const includes = (shop: string) => Boolean(mask & (index.get(shop) ?? 0n))
  const buy = (lot: Lot, copies: number) => {
    cost += copies * lot.price
    used |= index.get(lot.shop) ?? 0n
  }
  for (const demand of demands) missing += fillDemand(demand, includes, buy)
  for (const [i, fee] of shipping.entries()) if (fee && used & (1n << BigInt(i))) cost += fee
  return { missing, cost }
}

function better(a: Fill, b: Fill): boolean {
  return a.missing < b.missing || (a.missing === b.missing && a.cost < b.cost)
}

function combinationCount(n: number, k: number): number {
  let count = 1
  for (let i = 0; i < k; i += 1) count = (count * (n - i)) / (i + 1)
  return Math.round(count)
}

function* combinations(bits: readonly bigint[], k: number): Generator<bigint> {
  const pick = Array.from({ length: k }, (_, i) => i)
  for (;;) {
    yield pick.reduce((mask, i) => mask | (bits[i] ?? 0n), 0n)
    let i = k - 1
    while (i >= 0 && pick[i] === bits.length - k + i) i -= 1
    if (i < 0) return
    pick[i] = (pick[i] ?? 0) + 1
    for (let j = i + 1; j < k; j += 1) pick[j] = (pick[j - 1] ?? 0) + 1
  }
}

function popcount(mask: bigint): number {
  let count = 0
  for (let rest = mask; rest !== 0n; rest &= rest - 1n) count += 1
  return count
}

function localSearch(evaluate: (mask: bigint) => Fill, bits: readonly bigint[], k: number): bigint {
  let mask = 0n
  let current = evaluate(mask)
  for (let size = 0; size < k; size += 1) {
    let best: { mask: bigint; fill: Fill } | undefined
    for (const bit of bits) {
      if (mask & bit) continue
      const next = mask | bit
      const result = evaluate(next)
      if (best === undefined || better(result, best.fill)) best = { mask: next, fill: result }
    }
    if (best === undefined || !better(best.fill, current)) break
    mask = best.mask
    current = best.fill
  }
  for (let improved = true; improved;) {
    improved = false
    const moves: bigint[] = []
    for (const a of bits) {
      moves.push(mask ^ a)
      if (mask & a) for (const b of bits) if (!(mask & b)) moves.push((mask ^ a) | b)
    }
    for (const next of moves) {
      if (popcount(next) > k) continue
      const result = evaluate(next)
      if (better(result, current)) {
        mask = next
        current = result
        improved = true
        break
      }
    }
  }
  return mask
}

function chooseShops(
  demands: readonly Demand[],
  index: ReadonlyMap<string, bigint>,
  shipping: readonly number[],
  mode: ShopMode,
): { mask: bigint; exact: boolean } {
  const n = index.size
  if (mode.kind === "chosen") {
    const mask = mode.shops.reduce((bits, shop) => bits | (index.get(shop) ?? 0n), 0n)
    return { mask, exact: true }
  }
  const bits = [...index.values()]
  const evaluate = (mask: bigint) => fill(demands, index, shipping, mask)
  const k = Math.min(mode.maxShops, n)
  const free = shipping.every((fee) => fee === 0)
  // Without shipping another shop never costs more, so sets of exactly k shops are enough; with
  // shipping a smaller set can win, so every size up to k is tried.
  const sizes = free ? [k] : Array.from({ length: k }, (_, i) => i + 1)
  const count = sizes.reduce((sum, size) => sum + combinationCount(n, size), 0)
  if (count > EXACT_SET_LIMIT) return { mask: localSearch(evaluate, bits, k), exact: false }
  let best: { mask: bigint; fill: Fill } | undefined
  for (const size of sizes) {
    for (const mask of combinations(bits, size)) {
      const result = evaluate(mask)
      if (best === undefined || better(result, best.fill)) best = { mask, fill: result }
    }
  }
  return { mask: best?.mask ?? 0n, exact: true }
}

export function quoteDeck(input: QuoteInput): Quote {
  const shops = [...new Set(input.shops)]
  const allowed = new Set(shops)
  const index = new Map(shops.map((shop, i) => [shop, 1n << BigInt(i)]))
  const fees = new Map(shops.map((shop) => [shop, Math.max(0, input.shipping.get(shop) ?? 0)]))
  const demands = input.cards.map((card) =>
    demandOf(card, input.choices.get(card.key) ?? "code", input, allowed),
  )
  const { mask, exact } = chooseShops(demands, index, [...fees.values()], input.mode)
  const includes = (shop: string) => Boolean(mask & (index.get(shop) ?? 0n))
  const perShop = new Map<string, { total: number; copies: number }>()
  const cards = demands.map((demand): CardQuote => {
    const purchases = new Map<Lot, number>()
    const blockedFrom: number[] = []
    let blocked = 0
    let replaced = 0
    let subtotal = 0
    let copies = 0
    const replacedFrom: number[] = []
    for (const group of demand.groups) {
      copies += group.copies
      if (group.blockedFrom !== undefined) {
        blocked += group.copies
        blockedFrom.push(group.blockedFrom)
      }
    }
    const missing = fillDemand(demand, includes, (lot, take, group) => {
      if (group.replacedFrom !== undefined) {
        if (!replacedFrom.includes(group.replacedFrom)) replacedFrom.push(group.replacedFrom)
        replaced += take
      }
      purchases.set(lot, (purchases.get(lot) ?? 0) + take)
      subtotal += take * lot.price
      const shop = perShop.get(lot.shop) ?? { total: 0, copies: 0 }
      shop.total += take * lot.price
      shop.copies += take
      perShop.set(lot.shop, shop)
    })
    return {
      card: demand.card,
      lines: [...purchases].map(([lot, copies]) => ({ lot, copies })),
      copies,
      missing,
      blocked,
      blockedFrom,
      replaced,
      replacedFrom,
      noPrice: demand.groups.every((group) => group.lots.length === 0),
      subtotal,
    }
  })
  const used = [...perShop]
    .map(([shop, value]) => ({ shop, ...value, shipping: fees.get(shop) ?? 0 }))
    .toSorted((a, b) => b.total - a.total)
  const cardsTotal = cards.reduce((sum, card) => sum + card.subtotal, 0)
  const shippingTotal = used.reduce((sum, shop) => sum + shop.shipping, 0)
  return {
    cards,
    total: cardsTotal + shippingTotal,
    cardsTotal,
    shippingTotal,
    missingCopies: cards.reduce((sum, card) => sum + card.missing, 0),
    blockedCopies: cards.reduce((sum, card) => sum + card.blocked, 0),
    replacedCopies: cards.reduce((sum, card) => sum + card.replaced, 0),
    shops: used,
    exact,
  }
}

/** The cheapest current price of one printing in the allowed shops; undefined when none. */
export function lowestPrice(
  lots: readonly Lot[] | undefined,
  allowed: ReadonlySet<string>,
): number | undefined {
  let best: number | undefined
  for (const lot of lots ?? []) {
    if (allowed.has(lot.shop) && lot.price < (best ?? Infinity)) best = lot.price
  }
  return best
}

function premiumQuotas(
  card: DeckPriceCard,
  lots: ReadonlyMap<number, readonly Lot[]>,
  allowed: ReadonlySet<string>,
  rarities: ReadonlySet<string>,
): [number, number][] {
  const copies = copiesOf(card)
  const rated = acceptedPrintings(card, rarities).map((printing) => {
    const own = (lots.get(printing.intId) ?? [])
      .filter((lot) => allowed.has(lot.shop))
      .toSorted(byPrice)
    let left = copies
    let cost = 0
    for (const lot of own) {
      const take = Math.min(left, lot.stock)
      cost += take * lot.price
      left -= take
      if (left === 0) break
    }
    const stock = own.reduce((sum, lot) => sum + lot.stock, 0)
    return { intId: printing.intId, stock, cost, full: left === 0, low: own[0]?.price ?? -1 }
  })
  const best = rated.filter((item) => item.full).toSorted((a, b) => b.cost - a.cost)[0]
  if (best !== undefined) return [[best.intId, copies]]
  const quotas: [number, number][] = []
  let left = copies
  for (const item of rated.toSorted((a, b) => b.low - a.low)) {
    const take = Math.min(left, item.stock)
    if (take > 0) quotas.push([item.intId, take])
    left -= take
  }
  // What no shop has stays with the dearest printing, shown as missing.
  const first = quotas[0] ?? (rated[0] ? [rated[0].intId, 0] : undefined)
  if (left > 0 && first !== undefined) {
    if (quotas.length === 0) quotas.push(first)
    first[1] += left
  }
  return quotas
}

export function presetChoices(
  preset: PrintingPreset,
  cards: readonly DeckPriceCard[],
  lots: ReadonlyMap<number, readonly Lot[]>,
  shops: readonly string[],
  rarities: ReadonlySet<string>,
): Map<string, PrintingChoice> {
  const allowed = new Set(shops)
  return new Map(
    cards.map((card): [string, PrintingChoice] => {
      if (preset === "code") return [card.key, "code"]
      if (preset === "budget") return [card.key, "any"]
      return [card.key, { quotas: premiumQuotas(card, lots, allowed, rarities) }]
    }),
  )
}

function choiceKey(choice: PrintingChoice | undefined): string {
  return typeof choice === "object"
    ? "quotas:" + choice.quotas.map(([id, count]) => String(id) + "x" + String(count)).join(",")
    : String(choice)
}

export function presetOf(
  choices: ReadonlyMap<string, PrintingChoice>,
  presets: Readonly<Record<PrintingPreset, ReadonlyMap<string, PrintingChoice>>>,
): PrintingPreset | "custom" {
  for (const preset of ["code", "budget", "premium"] as const) {
    const expected = presets[preset]
    if (
      choices.size === expected.size &&
      [...expected].every(([key, choice]) => choiceKey(choices.get(key)) === choiceKey(choice))
    )
      return preset
  }
  return "custom"
}

/**
 * The lots each card may buy: the accepted grades, plus the lower grades the reader allowed for
 * that one card.
 */
export function acceptedLots(
  cards: readonly DeckPriceCard[],
  lots: ReadonlyMap<number, readonly Lot[]>,
  accepted: ReadonlySet<string>,
  extra: ReadonlyMap<string, ReadonlySet<string>>,
): Map<number, Lot[]> {
  const result = new Map<number, Lot[]>()
  for (const card of cards) {
    const grades = new Set([...accepted, ...(extra.get(card.key) ?? [])])
    for (const printing of card.printings)
      result.set(
        printing.intId,
        (lots.get(printing.intId) ?? []).filter((lot) => conditionAccepted(grades, lot.condition)),
      )
  }
  return result
}

/**
 * For a card short of copies, the cheapest lot of a printing it wants in a grade the reader has not
 * accepted, offered as a fallback.
 */
export function lowerGradeLot(
  card: DeckPriceCard,
  choice: PrintingChoice,
  lots: ReadonlyMap<number, readonly Lot[]>,
  accepted: ReadonlySet<string>,
  allowed: ReadonlySet<string>,
  rarities: ReadonlySet<string>,
): Lot | undefined {
  const acceptedIds = acceptedPrintings(card, rarities).map((printing) => printing.intId)
  const wanted =
    choice === "code"
      ? [...card.codeCopies.keys()].filter((id) => acceptedIds.includes(id))
      : choice === "any"
        ? acceptedIds
        : typeof choice === "number"
          ? [choice].filter((id) => acceptedIds.includes(id))
          : choice.quotas.map(([id]) => id).filter((id) => acceptedIds.includes(id))
  let best: Lot | undefined
  for (const id of wanted)
    for (const lot of lots.get(id) ?? [])
      if (
        allowed.has(lot.shop) &&
        !conditionAccepted(accepted, lot.condition) &&
        lot.price < (best?.price ?? Infinity)
      )
        best = lot
  return best
}
