import { describe, expect, it } from "vitest"

import {
  chartPrices,
  conditionGroups,
  historyMonths,
  japanDays,
  lowestOffer,
  shownShops,
} from "./compare"
import type { Offer, PriceIndex, PriceSeries } from "./data"
import { shopLink } from "./links"

const now = Date.parse("2026-03-01T12:00:00Z")
const index: PriceIndex = {
  generation: 3,
  catalog_data_version: "fixture",
  families: {},
  shops: "unused",
  shop_status: {
    "shop-a": { status: "paused", stale_after_hours: 13 },
    "shop-b": { status: "stale", stale_after_hours: 13 },
    "shop-c": { status: "withdrawn", stale_after_hours: 13 },
  },
}
const a: Offer = {
  listing_id: 1,
  item_id: null,
  shop: "shop-a",
  condition_group: "a",
  condition_native: "",
  variant: "",
  price: 1200,
  available: true,
  stock: 1,
  stock_precision: "exact",
  confirmed_at: "2026-03-01T01:00:00Z",
}
const sampleShop = {
  name: "shop-a",
  home_url: "https://shop-a.example/",
  search_url_template: null,
  product_url_template: null,
  stock_note: "exact",
} as const

describe("price comparison", () => {
  it("keeps Japanese dates and all three months in a February-spanning 30-day range", () => {
    const end = Date.parse("2026-02-28T15:00:00Z")
    const days = japanDays(end, 30)
    expect(days[0]).toBe("2026-01-31")
    expect(days.at(-1)).toBe("2026-03-01")
    expect(japanDays(end - 1, 30).at(-1)).toBe("2026-02-28")
    expect(historyMonths(days)).toEqual(["2026-01", "2026-02", "2026-03"])
    expect(historyMonths(japanDays(end, 90))).toHaveLength(4)
    expect(historyMonths(japanDays(end, 180))).toHaveLength(7)
  })

  it("counts unlabelled A stock and excludes stale, unavailable and nonordinary offers", () => {
    const fresh = { ...a, shop: "shop-b", price: 1100 }
    const offers = [
      a,
      fresh,
      { ...a, price: 300, variant: "sealed" },
      { ...a, price: 200, variant: "damaged" },
      { ...a, price: 100, available: false },
      { ...a, price: null },
      { ...a, price: null, available: false },
      { ...a, price: 1, confirmed_at: null },
      { ...a, price: 1, confirmed_at: "2026-02-28T00:00:00Z" },
      { ...a, price: 1, condition_group: "graded:psa:10" },
    ]
    expect(lowestOffer(offers, "a", now, index)).toBe(fresh)
    expect(lowestOffer([a], "a", now, index)).toBe(a)
    expect(lowestOffer([a], "a", now + 3 * 3_600_000, index)).toBeUndefined()
    const { variant: _missing, ...badOffer } = a
    expect(lowestOffer([badOffer], "a", now, index)).toBeUndefined()
    expect(
      shownShops(index, { "shop-a": sampleShop, "shop-b": sampleShop, "shop-c": sampleShop }),
    ).toEqual(["shop-a", "shop-b"])
  })

  it("separates company and grade and puts unknown last", () => {
    const offers = ["unknown", "graded:psa:10", "d", "graded:psa:9", "graded:bgs:9.5", "a"].map(
      (condition_group) => ({ ...a, condition_group }),
    )
    expect(conditionGroups(offers, [])).toEqual([
      "a",
      "d",
      "graded:bgs:9.5",
      "graded:psa:10",
      "graded:psa:9",
      "unknown",
    ])
  })

  it("uses the first Japanese date and array offsets, clips to the range, and preserves gaps", () => {
    const days = ["2026-02-01", "2026-02-02", "2026-02-03", "2026-02-04"]
    const series: PriceSeries[] = [
      {
        shop: "shop-a",
        condition_group: "a",
        variant: "",
        first_day: "2026-01-31",
        low_in_stock: [800],
      },
      {
        shop: "shop-a",
        condition_group: "a",
        variant: "",
        first_day: "2026-02-01",
        low_in_stock: [1000, null, 1250],
      },
      {
        shop: "shop-b",
        condition_group: "a",
        variant: "",
        first_day: "2026-02-01",
        low_in_stock: [1400, null, 1300],
      },
      {
        shop: "shop-a",
        condition_group: "a",
        variant: "sealed",
        first_day: "2026-02-04",
        low_in_stock: [500],
      },
    ]
    expect(chartPrices(series, days, "a", new Set(["shop-a", "shop-b"])).lowest).toEqual([
      1000,
      null,
      1250,
      null,
    ])
    expect(chartPrices(series, days, "a", new Set(["shop-b"])).lowest).toEqual([
      1400,
      null,
      1300,
      null,
    ])
  })

  it("joins months for the same native label while keeping other labels from that shop separate", () => {
    const days = ["2026-02-28", "2026-03-01", "2026-03-02"]
    const first = {
      shop: "shop-a",
      condition_group: "unknown",
      variant: "",
      condition_native: "合成標示 A",
      first_day: "2026-02-28",
      low_in_stock: [1000],
    }
    const series = [
      first,
      { ...first, first_day: "2026-03-01", low_in_stock: [900, null] },
      {
        ...first,
        condition_native: "合成標示 B",
        first_day: "2026-03-01",
        low_in_stock: [7000, 6800],
      },
    ]
    const chart = chartPrices(series, days, "unknown", new Set(["shop-a"]))
    expect(chart.traces.map((trace) => [trace.native, trace.values])).toEqual([
      ["合成標示 A", [1000, 900, null]],
      ["合成標示 B", [null, 7000, 6800]],
    ])
    expect(chart.lowest).toEqual([1000, 900, 6800])
    expect(chartPrices(series, days, "unknown", new Set()).traces).toEqual([])
  })
})

describe("shop links", () => {
  const home = "https://shop-a.example/about"
  const product = "https://shop-a.example/catalog/items/{item_id}"
  const search = "https://shop-a.example/catalog?query={card_no}&view=grid"
  const shop = {
    ...sampleShop,
    home_url: home,
    search_url_template: search,
    product_url_template: product,
  }
  const listing = { ...a, item_id: "42" }
  const card = "DEMO-001aⓈ/A"
  const searchHref = "https://shop-a.example/catalog?query=DEMO-001a%E2%93%88%2FA&view=grid"

  it("uses the supplied shop origin and encodes its product ID and search value", () => {
    expect(shopLink(listing, shop, card)).toBe("https://shop-a.example/catalog/items/42")
    const { item_id: _missing, ...withoutItem } = listing
    for (const value of [
      withoutItem,
      { ...listing, item_id: null },
      { ...listing, item_id: "../42" },
    ]) {
      expect(shopLink(value, shop, card)).toBe(searchHref)
    }
    expect(
      shopLink(
        { ...listing, shop: "shop-b" },
        {
          ...shop,
          home_url: "https://shop-b.example:8443/",
          product_url_template: "https://shop-b.example:8443/items/{item_id}/info",
        },
        card,
      ),
    ).toBe("https://shop-b.example:8443/items/42/info")
  })

  it.each([
    "https://shop-b.example/catalog?query={card_no}",
    "http://shop-a.example/catalog?query={card_no}",
    "https://login@shop-a.example/catalog?query={card_no}",
    "https://@shop-a.example/catalog?query={card_no}",
    "https://shop-a.example:8443/catalog?query={card_no}",
    "/catalog?query={card_no}",
    "https://shop-a.example/catalog/{card_no}",
    "https://shop-a.example/catalog?{card_no}=query",
    "https://shop-a.example/catalog?query=id-{card_no}",
    "https://shop-a.example/catalog?query={card_no}=suffix",
    "https://shop-a.example/catalog?query={card_no}&copy={card_no}",
    "https://shop-a.example/catalog?query={card_no}&other={item_id}",
    "https://shop-a.example/catalog?query={card_no}#",
    "https://shop-a.example/catalog?query={card_no}#section",
    "https://shop-a.example/catalog?query={card_no}&extra={",
    "https://shop-a.example/catalog?query={card_no}&extra=\\",
    "https://shop-a.example/cata\tlog?query={card_no}",
  ])("rejects an invalid search template %s", (search_url_template) => {
    expect(
      shopLink({ ...listing, item_id: null }, { ...shop, search_url_template }, card),
    ).toBeUndefined()
  })

  it.each([
    "https://shop-b.example/catalog/items/{item_id}",
    "https://shop-a.example/catalog/items/id-{item_id}",
    "https://shop-a.example/catalog/items/{item_id}.html",
    "https://shop-a.example/catalog?id={item_id}",
    "https://{item_id}/catalog",
    "https://shop-a.example/catalog/items/{item_id}?copy={item_id}",
    "https://shop-a.example/catalog/items/{item_id}#",
    "https://shop-a.example/catalog/items/{item_id}/..",
    "https://shop-a.example/catalog/items/{item_id}/%2e%2e",
  ])(
    "falls back to a valid search when a product template is invalid (%s)",
    (product_url_template) => {
      expect(shopLink(listing, { ...shop, product_url_template }, card)).toBe(searchHref)
    },
  )

  it("omits the link for an invalid home URL or an unencodable search value", () => {
    expect(shopLink(listing, { ...shop, home_url: "http://shop-a.example/" }, card)).toBeUndefined()
    expect(
      shopLink(listing, { ...shop, home_url: "https://person:pass@shop-a.example/" }, card),
    ).toBeUndefined()
    expect(shopLink({ ...listing, item_id: null }, shop, "\ud800")).toBeUndefined()
  })
})
