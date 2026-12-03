// @vitest-environment node
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"

import { expect, it } from "vitest"

import { chartPrices, shownShops } from "../src/prices/compare"
import { decodeHistory, decodeIndex, decodeLatest, decodeShops } from "../src/prices/data"
import { priceKey } from "../src/prices/paths"

it("keeps the contract's four documented synthetic files readable and content-addressed", () => {
  const docs = readFileSync(new URL("../../docs/schema/prices.md", import.meta.url), "utf8")
  const blocks = new Map<string, unknown>()
  for (const [, key, content] of docs.matchAll(
    /^### \x60(v1\/[^\x60]+)\x60\n\n\x60{3}json\n([\s\S]+?)^\x60{3}$/gm,
  )) {
    if (key === undefined || content === undefined) throw new Error("Missing example file")
    expect(priceKey("/prices-private/" + key)).toBe(key)
    if (key !== "v1/index.json") {
      const hash = createHash("sha256").update(content).digest("hex")
      expect(key).toContain("." + hash + ".json")
    }
    blocks.set(key, JSON.parse(content))
  }
  expect(blocks.size).toBe(4)
  const index = decodeIndex(blocks.get("v1/index.json"))
  const demo = index.families["demo"]
  const history = decodeHistory(blocks.get(demo?.history["2026-03"] ?? ""), "demo", "2026-03")
  const latest = decodeLatest(blocks.get(demo?.latest ?? ""), "demo")
  const shops = decodeShops(blocks.get(index.shops))
  const offer = latest.printings["100"]?.offers[0]
  const series = history.printings["100"]?.[0]
  expect(offer?.shop).toBe("shop-a")
  expect(shops[offer?.shop ?? ""]?.name).toBe("shop-a")
  expect(series?.first_day).toBe("2026-03-01")
  expect(series?.low_in_stock).toEqual([offer?.price, null, 1210])
  expect(series).toMatchObject({ covered_hours: [0, 3.5, 1.5], in_stock_hours: [0, 0, 1.5] })
  expect(
    chartPrices(
      series === undefined ? [] : [series],
      ["2026-03-01", "2026-03-02", "2026-03-03"],
      "a",
      new Set(["shop-a"]),
    ).lowest,
  ).toEqual([1200, null, 1210])
  expect(index.shop_status["shop-a"]?.stale_after_hours).toBe(13)
  expect(
    latest.printings["100"]?.offers.filter((row) => row.price === null).map((row) => row.available),
  ).toEqual([false, true])
  expect(history.printings["100"]?.slice(1).map((line) => line.condition_native)).toEqual([
    "合成標示 A",
    "合成標示 B",
  ])
})

const historySeries = {
  shop: "shop-a",
  condition_group: "unknown",
  condition_native: "合成品相",
  variant: "",
  first_day: "2026-02-27",
  open: [1000, null],
  high: [1000, null],
  low: [1000, null],
  close: [1000, null],
  covered_hours: [0, null],
  in_stock_hours: [1.5, null],
  low_in_stock: [1000, null],
}

const syntheticShop = {
  name: "Sample",
  home_url: "https://shop.example/",
  currency: "JPY",
  stock_note: "none",
  product_url_template: null,
  search_url_template: null,
}

it("uses opaque shop IDs and requires an own status entry", () => {
  const listing = decodeHistory(
    {
      format: "sve-price/history@1",
      owner: "demo",
      month: "2026-02",
      printings: { "100": [{ ...historySeries, shop: "Shop.A" }] },
    },
    "demo",
    "2026-02",
  )
  const shops = decodeShops({
    format: "sve-price/shops@1",
    shops: { "Shop.A": syntheticShop, ["__proto__"]: syntheticShop, constructor: syntheticShop },
  })
  const ok = { status: "ok", stale_after_hours: 13 }
  const index = decodeIndex({
    format: "sve-price/index@1",
    generation: 1,
    catalog_data_version: "fixture",
    shops: "v1/shops." + "a".repeat(64) + ".json",
    families: {},
    shop_status: { "Shop.A": ok, ["__proto__"]: ok },
  })
  expect(listing.printings["100"]?.[0]?.shop).toBe("Shop.A")
  expect(shownShops(index, shops)).toEqual(["Shop.A", "__proto__"])
})

it.each(["", "a".repeat(129), "shop/a", "shop\\a", "shop\u0085"])(
  "rejects an invalid shop ID (%j)",
  (shopId) => {
    expect(() =>
      decodeShops({ format: "sve-price/shops@1", shops: { [shopId]: syntheticShop } }),
    ).toThrow("Invalid price data")
  },
)

it.each([
  { first_day: "2026-02-30" },
  { first_day: "2026-02-28" },
  { first_day: "2026-03-01" },
  { close: [1000] },
  { low_in_stock: [null] },
  { high: ["1000", null] },
  { in_stock_hours: [0.11, null] },
  { condition_native: undefined },
])("rejects a malformed history series (%o)", (patch) => {
  const data = {
    format: "sve-price/history@1",
    owner: "demo",
    month: "2026-02",
    printings: { "100": [{ ...historySeries, ...patch }] },
  }
  expect(() => decodeHistory(data, "demo", "2026-02")).toThrow("Invalid price data")
})

it("rejects a zero-priced offer", () => {
  const data = {
    format: "sve-price/latest@1",
    owner: "demo",
    printings: {
      "100": {
        card_no: "DEMO-001",
        variant_key: "",
        offers: [
          {
            listing_id: 21,
            shop: "shop-a",
            condition_group: "a",
            condition_native: "",
            variant: "",
            price: 0,
            available: true,
            stock: 2,
            stock_precision: "exact",
            item_id: null,
          },
        ],
      },
    },
  }
  expect(() => decodeLatest(data, "demo")).toThrow("Invalid price data")
})
