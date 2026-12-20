import type { Offer, Shops } from "../../../web/src/prices/data"
import type { CardData } from "../data/load"
import type { PrivatePrices } from "./source"

// Made-up quotes for every printing, so the command-line trial and the tests can draw a
// price preview without the private price data: shops with invented names, and between them
// every state a quote can be in.

const HOUR = 3_600_000
const SHOPS = Array.from("ABCDEF")

function sampleOffers(intId: number, now: number): Offer[] {
  let seed = (intId ^ (intId / 2 ** 32)) >>> 0
  const next = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return seed % 40
  }
  const base = 4500 + next() * 100
  const offer = (
    shop: string,
    age: number,
    price: number | null,
    details: Partial<Offer> = {},
  ): Offer => ({
    listing_id: shop.charCodeAt(0),
    shop,
    item_id: String(intId),
    price,
    available: true,
    stock: null,
    stock_precision: "none",
    confirmed_at: new Date(now - age * HOUR).toISOString(),
    condition_group: "a",
    condition_native: "",
    variant: "",
    ...details,
  })
  return [
    offer("A", 1, base + next() * 50, { stock: 3, stock_precision: "exact" }),
    offer("B", 2, base + next() * 50, { stock: 2, stock_precision: "lower_bound" }),
    offer("B", 2, base - 900, {
      listing_id: 100,
      item_id: `${String(intId)}001`,
      condition_group: "b",
      stock: 1,
      stock_precision: "exact",
    }),
    offer("C", 3, base - 800, { available: false, stock: 0, stock_precision: "exact" }),
    offer("D", 4, null),
    offer("E", 15, base - 600, { stock: 1, stock_precision: "exact" }),
    offer("F", 5, null, { available: false, stock: 0, stock_precision: "exact" }),
    offer("F", 5, base + 9000, {
      listing_id: 101,
      item_id: `${String(intId)}002`,
      condition_group: "graded:psa:10",
      stock: 1,
      stock_precision: "exact",
    }),
    offer("A", 6, base - 300, {
      listing_id: 102,
      item_id: `${String(intId)}003`,
      variant: "sealed",
    }),
  ]
}

/** What loading the prices returns, with sample quotes for every printing of the card data. */
export function samplePrices(data: CardData, now = Date.now()): PrivatePrices {
  const shops: Shops = Object.fromEntries(
    SHOPS.map((id) => [
      id,
      {
        name: `Sample Shop ${id}`,
        home_url: "https://example.invalid",
        product_url_template: `https://example.invalid/shop-${id.toLowerCase()}/items/{item_id}`,
        search_url_template: null,
        stock_note: "exact",
      },
    ]),
  )
  return {
    checkedAt: now,
    book: {
      shops,
      index: {
        generation: 1,
        catalog_data_version: data.dataVersion,
        shops: "",
        shop_status: Object.fromEntries(
          SHOPS.map((id) => [id, { status: "ok", stale_after_hours: 13 }]),
        ),
        families: {},
      },
      printings: Object.fromEntries(
        [...data.printingByIntId].map(([intId, { region, printingId }]) => [
          String(intId),
          {
            card_no: data.regions[region].catalog.summary(printingId)?.cardNo ?? "",
            variant_key: "",
            offers: sampleOffers(intId, now),
          },
        ]),
      ),
    },
  }
}
