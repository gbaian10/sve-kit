import { FAMILY_CODE, historyKeyFits, latestKeyFits, MONTH, SHOPS_KEY } from "./paths"

interface ShopStatus {
  readonly status: "ok" | "paused" | "stale" | "withdrawn"
  readonly stale_after_hours: number
}

interface FamilyFiles {
  readonly latest: string | null
  readonly history: Readonly<Record<string, string>>
}

export interface PriceIndex {
  readonly generation: number
  readonly catalog_data_version: string
  readonly shops: string
  readonly shop_status: Readonly<Record<string, ShopStatus>>
  readonly families: Readonly<Record<string, FamilyFiles>>
}

type StockPrecision = "exact" | "lower_bound" | "none"

export interface Offer {
  readonly listing_id: number
  readonly shop: string
  readonly item_id?: string | null
  readonly condition_group: string
  readonly condition_native: string
  readonly variant?: string
  readonly price: number | null
  readonly available: boolean
  readonly stock: number | null
  readonly stock_precision: StockPrecision
  readonly confirmed_at?: string | null
}

interface LatestPrinting {
  readonly card_no: string
  readonly variant_key: string
  readonly offers: readonly Offer[]
}

export interface LatestPrices {
  readonly owner: string
  readonly printings: Readonly<Record<string, LatestPrinting>>
}

export interface PriceSeries {
  readonly shop: string
  readonly condition_group: string
  readonly variant?: string
  readonly condition_native?: string
  readonly first_day: string
  readonly low_in_stock: readonly (number | null)[]
}

export interface HistoryPrices {
  readonly owner: string
  readonly month: string
  readonly printings: Readonly<Record<string, readonly PriceSeries[]>>
}

export interface Shop {
  readonly name: string
  readonly home_url: string
  readonly product_url_template: string | null
  readonly search_url_template: string | null
  readonly stock_note: StockPrecision
}

export type Shops = Readonly<Record<string, Shop>>

export const DAY_MS = 86_400_000
const PRICE_COLUMNS = ["open", "high", "low", "close", "low_in_stock"] as const
const HOURS_COLUMNS = ["covered_hours", "in_stock_hours"] as const

const CONDITION = /^(?:a-?|[bcd]|graded:[a-z0-9]+:[0-9]+(?:\.[0-9]+)?|unknown)$/
const DAY = /^(20[0-9]{2}-(?:0[1-9]|1[0-2]))-(?:0[1-9]|[12][0-9]|3[01])$/
const FORBIDDEN_SHOP_ID_CHAR = /[/\\\p{Cc}]/u

function shopId(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 128 &&
    !FORBIDDEN_SHOP_ID_CHAR.test(value)
  )
}

export function shopEntry<T>(entries: Readonly<Record<string, T>>, id: string): T | undefined {
  return Object.hasOwn(entries, id) ? entries[id] : undefined
}

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value)
}

function text(value: unknown): value is string {
  return typeof value === "string"
}

function nullableText(value: unknown): boolean {
  return value === null || text(value)
}

function whole(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0
}

function id(value: string): boolean {
  return /^[1-9][0-9]*$/.test(value)
}

function stockPrecision(value: unknown): boolean {
  return value === "exact" || value === "lower_bound" || value === "none"
}

function group(value: Record<string, unknown>): boolean {
  return (
    shopId(value["shop"]) &&
    text(value["condition_group"]) &&
    CONDITION.test(value["condition_group"]) &&
    (value["variant"] === undefined || text(value["variant"]))
  )
}

function validOffer(value: unknown): boolean {
  return (
    record(value) &&
    group(value) &&
    whole(value["listing_id"]) &&
    (value["item_id"] === undefined || nullableText(value["item_id"])) &&
    text(value["condition_native"]) &&
    (value["price"] === null || positivePrice(value["price"])) &&
    typeof value["available"] === "boolean" &&
    (value["stock"] === null || whole(value["stock"])) &&
    stockPrecision(value["stock_precision"]) &&
    (value["confirmed_at"] === undefined || nullableText(value["confirmed_at"]))
  )
}

function positivePrice(value: unknown): boolean {
  return whole(value) && value > 0
}

function hours(value: unknown): boolean {
  return typeof value === "number" && value >= 0 && Number.isSafeInteger(value * 10)
}

function validColumn(value: unknown, length: number, valid: (point: unknown) => boolean): boolean {
  return (
    Array.isArray(value) &&
    value.length === length &&
    value.every((point: unknown) => point === null || valid(point))
  )
}

function validSeries(value: unknown, month: string, nextMonth: number): boolean {
  if (!record(value) || !group(value)) return false
  const native = value["condition_native"]
  if (
    value["condition_group"] === "unknown" ? !text(native) : native !== undefined && !text(native)
  )
    return false
  const first = value["first_day"]
  const lows = value["low_in_stock"]
  if (!text(first) || DAY.exec(first)?.[1] !== month || !Array.isArray(lows)) return false
  if (!(Date.parse(first) + Math.max(1, lows.length) * DAY_MS <= nextMonth)) return false
  return (
    PRICE_COLUMNS.every((key) => validColumn(value[key], lows.length, whole)) &&
    HOURS_COLUMNS.every((key) => validColumn(value[key], lows.length, hours))
  )
}

function validShop(value: unknown): boolean {
  return (
    record(value) &&
    text(value["name"]) &&
    value["name"].trim() !== "" &&
    text(value["home_url"]) &&
    value["currency"] === "JPY" &&
    nullableText(value["product_url_template"]) &&
    nullableText(value["search_url_template"]) &&
    stockPrecision(value["stock_note"])
  )
}

function validShopStatus(value: unknown): boolean {
  if (!record(value)) return false
  const status = value["status"]
  const hours = value["stale_after_hours"]
  return (
    (status === "ok" || status === "paused" || status === "stale" || status === "withdrawn") &&
    typeof hours === "number" &&
    Number.isFinite(hours) &&
    hours > 0
  )
}

function validFamily(value: unknown, code: string): boolean {
  return (
    record(value) &&
    FAMILY_CODE.test(code) &&
    (value["latest"] === null || (text(value["latest"]) && latestKeyFits(value["latest"], code))) &&
    record(value["history"]) &&
    Object.entries(value["history"]).every(
      ([month, key]) => text(key) && historyKeyFits(key, code, month),
    )
  )
}

function invalid(): never {
  throw new Error("Invalid price data")
}

export function decodeIndex(value: unknown): PriceIndex {
  if (
    !record(value) ||
    value["format"] !== "sve-price/index@1" ||
    !whole(value["generation"]) ||
    !text(value["catalog_data_version"]) ||
    !text(value["shops"]) ||
    !SHOPS_KEY.test(value["shops"]) ||
    !record(value["families"]) ||
    !Object.entries(value["families"]).every(([code, family]) => validFamily(family, code)) ||
    !record(value["shop_status"]) ||
    !Object.entries(value["shop_status"]).every(
      ([shop, status]) => shopId(shop) && validShopStatus(status),
    )
  ) {
    invalid()
  }
  return value as unknown as PriceIndex
}

function printings(value: unknown, format: string, family: string): Record<string, unknown> {
  if (
    !record(value) ||
    value["format"] !== format ||
    value["owner"] !== family ||
    !record(value["printings"])
  ) {
    invalid()
  }
  return value["printings"]
}

export function decodeLatest(value: unknown, family: string): LatestPrices {
  const rows = printings(value, "sve-price/latest@1", family)
  for (const [key, row] of Object.entries(rows)) {
    if (
      !id(key) ||
      !record(row) ||
      !text(row["card_no"]) ||
      !text(row["variant_key"]) ||
      !Array.isArray(row["offers"]) ||
      !row["offers"].every(validOffer)
    ) {
      invalid()
    }
  }
  return value as LatestPrices
}

export function decodeHistory(value: unknown, family: string, month: string): HistoryPrices {
  if (!MONTH.test(month) || !record(value) || value["month"] !== month) invalid()
  const rows = printings(value, "sve-price/history@1", family)
  const nextMonth = new Date(month + "-01")
  nextMonth.setUTCMonth(nextMonth.getUTCMonth() + 1)
  for (const [key, row] of Object.entries(rows)) {
    if (
      !id(key) ||
      !Array.isArray(row) ||
      !row.every((series: unknown) => validSeries(series, month, nextMonth.getTime()))
    ) {
      invalid()
    }
  }
  return value as unknown as HistoryPrices
}

export function decodeShops(value: unknown): Shops {
  if (
    !record(value) ||
    value["format"] !== "sve-price/shops@1" ||
    !record(value["shops"]) ||
    !Object.entries(value["shops"]).every(([id, shop]) => shopId(id) && validShop(shop))
  ) {
    invalid()
  }
  return value["shops"] as Shops
}
