import { describe, expect, it } from "vitest"

import type { Offer } from "../data"
import {
  acceptedLots,
  conditionAccepted,
  type DeckPriceCard,
  type Lot,
  lotsOf,
  lowerGradeLot,
  presetChoices,
  presetOf,
  type PrintingChoice,
  quoteDeck,
  type ShopMode,
} from "./calc"

const ALL_RARITIES = new Set(["sr", "sl", "pr"])
const SHOPS = ["shop-a", "shop-b", "shop-c"]

function card(
  key: string,
  code: Record<number, number>,
  printings: [number, string][],
): DeckPriceCard {
  return {
    key,
    name: key,
    sections: ["main"],
    codeCopies: new Map(Object.entries(code).map(([id, count]) => [Number(id), count])),
    printings: printings.map(([intId, rarityToken]) => ({
      intId,
      cardNo: "X-" + String(intId),
      rarity: rarityToken.toUpperCase(),
      rarityToken,
    })),
  }
}

let listing = 0
function lot(intId: number, shop: string, price: number, stock: number): Lot {
  listing += 1
  return {
    intId,
    shop,
    price,
    stock,
    stockUnknown: false,
    stockAtLeast: false,
    listingId: listing,
    condition: "a",
    itemId: null,
  }
}

function lotMap(lots: Lot[]): Map<number, Lot[]> {
  const map = new Map<number, Lot[]>()
  for (const item of lots) map.set(item.intId, [...(map.get(item.intId) ?? []), item])
  return map
}

function quote(
  cards: DeckPriceCard[],
  lots: Map<number, Lot[]>,
  mode: ShopMode,
  options: {
    readonly choices?: Map<string, PrintingChoice>
    readonly rarities?: ReadonlySet<string>
    readonly outsideRarity?: "missing" | "replace"
    readonly shipping?: Record<string, number>
    readonly shops?: string[]
  } = {},
) {
  return quoteDeck({
    cards,
    lots,
    choices: options.choices ?? new Map(),
    shops: options.shops ?? SHOPS,
    rarities: options.rarities ?? ALL_RARITIES,
    outsideRarity: options.outsideRarity ?? "missing",
    shipping: new Map(Object.entries(options.shipping ?? {})),
    mode,
  })
}

const UP_TO_FOUR_SHOPS: ShopMode = { kind: "cheapest", maxShops: 4 }

describe("quoteDeck", () => {
  it("splits copies across lots when one shop has too few", () => {
    const cards = [card("one", { 1: 3 }, [[1, "sr"]])]
    const lots = lotMap([lot(1, "shop-a", 100, 2), lot(1, "shop-b", 150, 5)])
    const result = quote(cards, lots, UP_TO_FOUR_SHOPS)
    expect(result.total).toBe(350)
    expect(result.cards[0]?.lines.map((line) => line.copies)).toEqual([2, 1])
  })

  it("finds the cheapest set of at most N shops, not the greedy one", () => {
    // Greedy would take shop-a for the cheap first card and pay dearly for the second.
    const cards = [card("one", { 1: 1 }, [[1, "sr"]]), card("two", { 2: 1 }, [[2, "sr"]])]
    const lots = lotMap([
      lot(1, "shop-a", 10, 1),
      lot(1, "shop-b", 30, 1),
      lot(2, "shop-a", 500, 1),
      lot(2, "shop-b", 40, 1),
      lot(2, "shop-c", 20, 1),
    ])
    expect(quote(cards, lots, { kind: "cheapest", maxShops: 1 }).total).toBe(70)
    const two = quote(cards, lots, { kind: "cheapest", maxShops: 2 })
    expect(two.total).toBe(30)
    expect(two.shops.map((shop) => shop.shop).sort()).toEqual(["shop-a", "shop-c"])
    expect(two.exact).toBe(true)
  })

  it("prefers filling every copy over a lower partial total", () => {
    const cards = [card("one", { 1: 2 }, [[1, "sr"]])]
    const lots = lotMap([lot(1, "shop-a", 10, 1), lot(1, "shop-b", 90, 2)])
    const result = quote(cards, lots, { kind: "cheapest", maxShops: 1 })
    expect(result.missingCopies).toBe(0)
    expect(result.total).toBe(180)
  })

  it("adds shipping once per shop bought from and lets it steer the shop set", () => {
    const cards = [card("one", { 1: 1 }, [[1, "sr"]]), card("two", { 2: 1 }, [[2, "sr"]])]
    const lots = lotMap([
      lot(1, "shop-a", 100, 1),
      lot(2, "shop-a", 100, 1),
      lot(1, "shop-b", 60, 1),
      lot(2, "shop-c", 60, 1),
    ])
    // Without shipping two cheap shops win; with it one shop that has both is cheaper.
    expect(quote(cards, lots, { kind: "cheapest", maxShops: 2 }).total).toBe(120)
    const shipped = quote(
      cards,
      lots,
      { kind: "cheapest", maxShops: 2 },
      { shipping: { "shop-a": 50, "shop-b": 200, "shop-c": 200 } },
    )
    expect(shipped.total).toBe(250)
    expect(shipped.cardsTotal).toBe(200)
    expect(shipped.shippingTotal).toBe(50)
    expect(shipped.shops).toEqual([{ shop: "shop-a", total: 200, copies: 2, shipping: 50 }])
  })

  it("charges no shipping for a chosen shop it buys nothing from", () => {
    const cards = [card("one", { 1: 1 }, [[1, "sr"]])]
    const lots = lotMap([lot(1, "shop-a", 100, 1)])
    const result = quote(
      cards,
      lots,
      { kind: "chosen", shops: ["shop-a", "shop-b"] },
      { shipping: { "shop-a": 30, "shop-b": 40 } },
    )
    expect(result.total).toBe(130)
  })

  it("marks shortages in chosen shops and keeps them out of the total", () => {
    const cards = [card("one", { 1: 3 }, [[1, "sr"]]), card("two", { 2: 1 }, [[2, "sr"]])]
    const lots = lotMap([lot(1, "shop-a", 100, 1)])
    const result = quote(cards, lots, { kind: "chosen", shops: ["shop-a"] })
    expect(result.total).toBe(100)
    expect(result.missingCopies).toBe(3)
    expect(result.cards[1]?.noPrice).toBe(true)
  })

  it("marks a code printing outside the accepted rarities as missing by default", () => {
    const cards = [
      card("one", { 1: 2 }, [
        [1, "sl"],
        [2, "sr"],
      ]),
    ]
    const lots = lotMap([lot(1, "shop-a", 900, 5), lot(2, "shop-b", 50, 5)])
    const result = quote(cards, lots, UP_TO_FOUR_SHOPS, { rarities: new Set(["sr"]) })
    expect(result.total).toBe(0)
    expect(result.blockedCopies).toBe(2)
    expect(result.missingCopies).toBe(2)
    expect(result.cards[0]?.noPrice).toBe(true)
  })

  it("replaces such a printing with the cheapest accepted one when asked", () => {
    const cards = [
      card("one", { 1: 2 }, [
        [1, "sl"],
        [2, "sr"],
      ]),
    ]
    const lots = lotMap([lot(1, "shop-a", 900, 5), lot(2, "shop-b", 50, 5)])
    const result = quote(cards, lots, UP_TO_FOUR_SHOPS, {
      rarities: new Set(["sr"]),
      outsideRarity: "replace",
    })
    expect(result.total).toBe(100)
    expect(result.replacedCopies).toBe(2)
    expect(result.cards[0]?.replacedFrom).toEqual([1])
  })

  it("reserves the coded printing's stock before buying replacements", () => {
    const cards = [
      card("one", { 1: 2, 2: 1, 3: 1 }, [
        [1, "sl"],
        [2, "sr"],
        [3, "pr"],
      ]),
    ]
    const lots = lotMap([lot(2, "shop-a", 50, 2), lot(2, "shop-b", 60, 1)])
    const options = { rarities: new Set(["sr"]), outsideRarity: "replace" as const }
    const oneShop = quote(cards, lots, { kind: "cheapest", maxShops: 1 }, options)
    expect(oneShop.missingCopies).toBe(2)
    expect(oneShop.replacedCopies).toBe(1)
    expect(oneShop.cards[0]?.lines.map((line) => line.copies)).toEqual([2])

    const twoShops = quote(cards, lots, { kind: "cheapest", maxShops: 2 }, options)
    expect(twoShops.missingCopies).toBe(1)
    expect(twoShops.replacedCopies).toBe(2)
    expect(twoShops.cards[0]?.replacedFrom).toEqual([1])
    expect(twoShops.total).toBe(160)
  })

  it("considers shops beyond a 32-bit mask in both shop modes", () => {
    const shops = Array.from({ length: 35 }, (_, i) => "shop-" + String(i))
    const cards = [card("one", { 1: 1 }, [[1, "sr"]])]
    const lots = lotMap([lot(1, "shop-34", 90, 1)])
    expect(quote(cards, lots, { kind: "cheapest", maxShops: 1 }, { shops }).total).toBe(90)
    expect(quote(cards, lots, { kind: "chosen", shops: ["shop-34"] }, { shops }).total).toBe(90)
  })

  it("falls back to a local search past the exhaustive limit", () => {
    const shops = Array.from({ length: 28 }, (_, i) => "shop-" + String(i))
    const cards = Array.from({ length: 4 }, (_, i) =>
      card("c" + String(i), { [i + 1]: 1 }, [[i + 1, "sr"]]),
    )
    const lots = lotMap(cards.map((_, i) => lot(i + 1, "shop-" + String(i * 4), 10 + i, 1)))
    const result = quote(cards, lots, { kind: "cheapest", maxShops: 4 }, { shops })
    expect(result.exact).toBe(false)
    expect(result.missingCopies).toBe(0)
    expect(result.total).toBe(46)
  })
})

describe("high-end preset", () => {
  const premium = (one: DeckPriceCard, lots: Map<number, Lot[]>, rarities: ReadonlySet<string>) => {
    const choice = presetChoices("premium", [one], lots, SHOPS, rarities).get(one.key)
    return typeof choice === "object" ? choice.quotas : choice
  }

  it("takes the dearest printing the shops can supply in full", () => {
    const one = card("one", { 1: 3 }, [
      [1, "sr"],
      [2, "sl"],
      [3, "pr"],
    ])
    const lots = lotMap([
      lot(1, "shop-a", 50, 3),
      lot(2, "shop-a", 900, 1),
      lot(3, "shop-a", 300, 3),
    ])
    // The SL is dearer but has one copy; the PR has all three.
    expect(premium(one, lots, ALL_RARITIES)).toEqual([[3, 3]])
  })

  it("mixes printings from the dearest down when none has every copy", () => {
    const cards = [
      card("one", { 1: 3 }, [
        [1, "sr"],
        [2, "sl"],
      ]),
    ]
    const lots = lotMap([lot(1, "shop-a", 50, 1), lot(2, "shop-b", 900, 1)])
    const choices = presetChoices("premium", cards, lots, SHOPS, ALL_RARITIES)
    // One SL, one SR, and the third copy nobody has stays with the SL as missing.
    expect(choices.get("one")).toEqual({
      quotas: [
        [2, 2],
        [1, 1],
      ],
    })
    const result = quote(cards, lots, UP_TO_FOUR_SHOPS, { choices })
    expect(result.cards[0]?.lines.map((line) => line.lot.intId)).toEqual([2, 1])
    expect(result.missingCopies).toBe(1)
  })

  it("shows a shop limit as missing instead of buying a cheaper printing", () => {
    const cards = [
      card("one", { 1: 1 }, [
        [1, "sr"],
        [2, "sl"],
      ]),
    ]
    const lots = lotMap([lot(1, "shop-a", 50, 1), lot(2, "shop-b", 900, 1)])
    const choices = presetChoices("premium", cards, lots, SHOPS, ALL_RARITIES)
    const result = quote(cards, lots, { kind: "chosen", shops: ["shop-a"] }, { choices })
    expect(result.total).toBe(0)
    expect(result.missingCopies).toBe(1)
  })

  it("keeps to the accepted rarities", () => {
    const one = card("one", { 1: 1 }, [
      [1, "sr"],
      [2, "sl"],
    ])
    const lots = lotMap([lot(1, "shop-a", 50, 1), lot(2, "shop-a", 900, 1)])
    expect(premium(one, lots, new Set(["sr"]))).toEqual([[1, 1]])
    expect(premium(one, lots, new Set())).toEqual([])
  })
})

describe("presetOf", () => {
  it("names the preset the choices match, else custom", () => {
    const cards = [card("one", { 1: 1 }, [[1, "sr"]])]
    const lots = lotMap([lot(1, "shop-a", 50, 1)])
    const presets = {
      code: presetChoices("code", cards, lots, SHOPS, ALL_RARITIES),
      budget: presetChoices("budget", cards, lots, SHOPS, ALL_RARITIES),
      premium: presetChoices("premium", cards, lots, SHOPS, ALL_RARITIES),
    }
    expect(presetOf(new Map([["one", "any"]]), presets)).toBe("budget")
    expect(presetOf(new Map([["one", { quotas: [[1, 1]] }]]), presets)).toBe("premium")
    expect(presetOf(new Map([["one", 1]]), presets)).toBe("custom")
  })
})

describe("lotsOf", () => {
  const offer = (patch: Partial<Offer>): Offer => ({
    listing_id: 1,
    shop: "shop-a",
    condition_group: "a",
    condition_native: "",
    variant: "",
    price: 100,
    available: true,
    stock: 4,
    stock_precision: "exact",
    item_id: "17",
    ...patch,
  })

  it("keeps only buyable ordinary listings and reads stock bounds", () => {
    const lots = lotsOf(
      7,
      [
        offer({}),
        offer({ listing_id: 2, variant: "sealed" }),
        offer({ listing_id: 3, condition_group: "b" }),
        offer({ listing_id: 4, available: false }),
        offer({ listing_id: 5, stock: 11, stock_precision: "lower_bound" }),
        offer({ listing_id: 6, stock: null, stock_precision: "none", item_id: null }),
        offer({ listing_id: 7, price: null }),
        offer({ listing_id: 8, stock: 0 }),
      ],
      () => false,
    )
    expect(
      lots.map((item) => [
        item.listingId,
        item.stock,
        item.stockAtLeast,
        item.stockUnknown,
        item.itemId,
      ]),
    ).toEqual([
      [1, 4, false, false, "17"],
      [3, 4, false, false, "17"],
      [5, 11, true, false, "17"],
      [6, 1, false, true, null],
    ])
  })

  it("drops stale listings", () => {
    expect(lotsOf(7, [offer({})], () => true)).toEqual([])
  })
})

describe("accepted grades", () => {
  const graded = (intId: number, condition: string, price: number): Lot => ({
    ...lot(intId, "shop-a", price, 1),
    condition,
  })

  it("keeps the accepted grades, every graded copy under one grade, plus a card's own extras", () => {
    const one = card("one", { 1: 1 }, [[1, "sr"]])
    const two = card("two", { 2: 1 }, [[2, "sr"]])
    const lots = lotMap([
      graded(1, "a", 100),
      graded(1, "b", 50),
      graded(1, "graded:psa:10", 900),
      graded(2, "b", 40),
    ])
    const accepted = new Set(["a", "graded"])
    const kept = acceptedLots([one, two], lots, accepted, new Map([["two", new Set(["b"])]]))
    expect(kept.get(1)?.map((item) => item.condition)).toEqual(["a", "graded:psa:10"])
    expect(kept.get(2)?.map((item) => item.condition)).toEqual(["b"])
    expect(conditionAccepted(accepted, "graded:bgs:9.5")).toBe(true)
  })

  it("offers the cheapest copy of a wanted printing in a grade left out", () => {
    const one = card("one", { 1: 1 }, [
      [1, "sr"],
      [2, "sl"],
    ])
    const lots = lotMap([
      graded(1, "a", 10),
      graded(1, "d", 40),
      graded(1, "c", 60),
      graded(2, "c", 20),
    ])
    const accepted = new Set(["b"])
    const kept = acceptedLots([one], lots, accepted, new Map())
    const [asCoded] = quote([one], kept, UP_TO_FOUR_SHOPS).cards
    const [any] = quote([one], kept, UP_TO_FOUR_SHOPS, { choices: new Map([["one", "any"]]) }).cards
    if (asCoded === undefined || any === undefined) throw new Error("Expected a card quote")
    expect(lowerGradeLot(asCoded, lots, accepted, new Set(SHOPS), undefined)?.price).toBe(40)
    expect(lowerGradeLot(any, lots, accepted, new Set(SHOPS), undefined)?.price).toBe(20)
    expect(lowerGradeLot(asCoded, lots, accepted, new Set(["shop-b"]), undefined)).toBeUndefined()
  })

  it("offers low grades only for unfilled printing groups, including automatic replacements", () => {
    const one = card("one", { 1: 1, 2: 1, 3: 1 }, [
      [1, "sr"],
      [2, "sl"],
      [3, "pr"],
    ])
    const lots = lotMap([graded(1, "a", 50), graded(1, "b", 5), graded(2, "b", 10)])
    const accepted = new Set(["a"])
    const kept = acceptedLots([one], lots, accepted, new Map())
    const rarities = new Set(["sr", "sl"])
    const [row] = quote([one], kept, UP_TO_FOUR_SHOPS, {
      choices: new Map([
        [
          "one",
          {
            quotas: [
              [1, 1],
              [3, 2],
            ],
          },
        ],
      ]),
    }).cards
    if (row === undefined) throw new Error("Expected a card quote")
    expect(lowerGradeLot(row, lots, accepted, new Set(SHOPS), undefined)).toBeUndefined()

    const coded = card("coded", { 3: 1 }, [
      [2, "sl"],
      [3, "pr"],
    ])
    const [replacing] = quote([coded], new Map(), UP_TO_FOUR_SHOPS, {
      rarities,
      outsideRarity: "replace",
    }).cards
    if (replacing === undefined) throw new Error("Expected a card quote")
    expect(lowerGradeLot(replacing, lots, accepted, new Set(SHOPS), undefined)?.intId).toBe(2)
  })
})
