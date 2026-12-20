import "fake-indexeddb/auto"

import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest"

import { routes } from "../../app/routes"
import { type DeckCodePayload, encodeDeckCode } from "../../domain/deck/code"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { TestAppWorker } from "../../test-utils/app-workers"
import { routeFixtureFetch, stubFixtureFetch } from "../../test-utils/fixture-fetch"
import { setPricePrefs } from "../prefs"

const SHOPS = "v1/shops." + "b".repeat(64) + ".json"
const LATEST = {
  bp01: "v1/latest/bp01." + "1".repeat(64) + ".json",
  sd01: "v1/latest/sd01." + "2".repeat(64) + ".json",
}
const confirmed = new Date().toISOString()

const offer = (shop: string, price: number, stock: number, extra: object = {}) => ({
  listing_id: price * 10 + stock,
  shop,
  condition_group: "a",
  condition_native: "",
  variant: "",
  item_id: null,
  price,
  available: true,
  stock,
  stock_precision: "exact",
  confirmed_at: confirmed,
  ...extra,
})

const files: Record<string, unknown> = {
  "v1/index.json": {
    format: "sve-price/index@1",
    generation: 1,
    catalog_data_version: "fixture",
    shops: SHOPS,
    families: {
      bp01: { latest: LATEST.bp01, history: {} },
      sd01: { latest: LATEST.sd01, history: {} },
    },
    shop_status: {
      "shop-a": { status: "ok", stale_after_hours: 13 },
      "shop-b": { status: "ok", stale_after_hours: 13 },
    },
  },
  [SHOPS]: {
    format: "sve-price/shops@1",
    shops: {
      "shop-a": {
        name: "Shop A",
        home_url: "https://shop-a.example/",
        currency: "JPY",
        stock_note: "exact",
        product_url_template: "https://shop-a.example/items/{item_id}",
        search_url_template: null,
      },
      "shop-b": {
        name: "Shop B",
        home_url: "https://shop-b.example/",
        currency: "JPY",
        stock_note: "exact",
        product_url_template: null,
        search_url_template: "https://shop-b.example/search?q={card_no}",
      },
    },
  },
  [LATEST.bp01]: {
    format: "sve-price/latest@1",
    owner: "bp01",
    printings: {
      "1001": { card_no: "BP01-001", variant_key: "", offers: [offer("shop-a", 100, 5)] },
      "1002": {
        card_no: "BP01-002",
        variant_key: "",
        offers: [offer("shop-a", 300, 3, { item_id: "12" }), offer("shop-b", 250, 1)],
      },
      "1102": { card_no: "BP01-002a", variant_key: "", offers: [offer("shop-b", 900, 3)] },
      "1003": {
        card_no: "BP01-003",
        variant_key: "",
        offers: [offer("shop-a", 40, 5, { condition_group: "b" })],
      },
    },
  },
  [LATEST.sd01]: {
    format: "sve-price/latest@1",
    owner: "sd01",
    printings: {
      "2001": { card_no: "SD01-001", variant_key: "", offers: [offer("shop-b", 500, 1)] },
    },
  },
}

const deck = (edition: "jp" | "en", patch: Partial<DeckCodePayload> = {}) =>
  encodeDeckCode({
    edition,
    format: "standard",
    basis: { kind: "class", classCode: "royal" },
    leader: 2001,
    main: [
      { intId: 1001, count: 2 },
      { intId: 1002, count: 3 },
    ],
    evolve: [],
    side: [],
    name: "Priced deck",
    ...patch,
  })

const requests: string[] = []
let failedShard: string | undefined

beforeAll(async () => {
  await stubFixtureFetch()
  routeFixtureFetch((url) => {
    if (!url.startsWith("/prices-private/")) return undefined
    const key = url.slice("/prices-private/".length)
    requests.push(key)
    if (key === failedShard) {
      failedShard = undefined
      return Promise.resolve(new Response(null, { status: 503 }))
    }
    return Promise.resolve(
      Object.hasOwn(files, key) ? Response.json(files[key]) : new Response(null, { status: 404 }),
    )
  })
})
beforeEach(() => {
  vi.stubGlobal("Worker", TestAppWorker)
  requests.length = 0
  failedShard = undefined
  prefsStore.set({ uiLanguage: "en", extensions: {} })
})
afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
})
afterAll(() => {
  routeFixtureFetch(undefined)
  vi.unstubAllGlobals()
})

async function open(code: string) {
  return renderRoutes(routes, { initialEntries: ["/decks/prices?d=" + code], language: "en" })
}

const total = () => screen.getByRole("region", { name: "Total" })

describe("deck prices", () => {
  it("prices a deck code, links each purchase and reacts to presets, limits and shipping", async () => {
    const user = userEvent.setup()
    await open(deck("jp"))
    await waitFor(
      () => {
        expect(total()).toHaveTextContent("￥1,550")
      },
      { timeout: 25_000 },
    )
    const details = screen.getByRole("region", { name: "Details" })
    const product = within(details).getAllByRole("link", {
      name: "Open the product page at Shop A",
    })
    expect(product.map((link) => link.getAttribute("href"))).toContain(
      "https://shop-a.example/items/12",
    )
    expect(product[0]).toHaveAttribute("target", "_blank")
    expect(
      within(details)
        .getAllByRole("link", { name: "Open the product page at Shop B" })
        .map((link) => link.getAttribute("href")),
    ).toContain("https://shop-b.example/search?q=BP01-002")

    await user.click(screen.getByRole("radio", { name: "High-end" }))
    expect(total()).toHaveTextContent("￥3,400")
    await user.click(screen.getByRole("radio", { name: "As coded" }))

    const comparison = screen.getByRole("region", { name: "Totals by preset" })
    expect(
      within(comparison)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual(["Printings", "≤ 2 shops", "Chosen shops"])

    await user.click(screen.getByRole("radio", { name: "1" }))
    expect(total()).toHaveTextContent("￥1,100")
    expect(total()).toHaveTextContent("1 cards missing or short")
    expect(screen.getByRole("region", { name: "Cards left out of the total" })).toBeVisible()

    await user.click(screen.getByRole("radio", { name: "2" }))
    await user.type(screen.getByLabelText("Shipping for Shop B"), "1000")
    expect(total()).toHaveTextContent("￥2,550")
    expect(total()).toHaveTextContent("Cards ￥1,550 + shipping ￥1,000")
  }, 60_000)

  it("keeps the filters on this device, marks rarities left out, and resets", async () => {
    const user = userEvent.setup()
    prefsStore.set({ extensions: { deckPrices: { conditions: ["a", "a-", "graded:psa:10"] } } })
    const view = await open(deck("jp"))
    const rarities = await screen.findByRole("group", { name: "Rarity" }, { timeout: 25_000 })
    const grades = within(screen.getByRole("group", { name: "Condition" }))
    expect(
      grades
        .getAllByRole("button")
        .slice(2)
        .map((button) => button.textContent),
    ).toEqual(["A", "A-", "B", "C", "D", "Graded", "Unclassified"])
    expect(grades.getByRole("button", { name: "Graded" })).toHaveAttribute("aria-pressed", "true")
    await user.click(within(rarities).getByRole("button", { name: "Clear" }))
    expect(total()).toHaveTextContent("￥0")
    expect(total()).toHaveTextContent("6 cards missing or short")

    await user.click(screen.getByRole("radio", { name: "Replace automatically" }))
    // Nothing is accepted, so there is nothing to replace with either.
    expect(total()).toHaveTextContent("6 cards missing or short")
    expect(total()).not.toHaveTextContent("cards replaced")

    view.unmount()
    await open(deck("jp"))
    expect(await screen.findByRole("region", { name: "Total" })).toHaveTextContent("￥0")
    expect(screen.getByRole("radio", { name: "Replace automatically" })).toBeChecked()

    await user.click(screen.getByRole("button", { name: "Reset filters" }))
    expect(total()).toHaveTextContent("￥1,550")
    expect(screen.getByRole("radio", { name: "Mark as missing" })).toBeChecked()
  }, 60_000)

  it("keeps chosen shops and reprices per-card high-end choices after adding the maybeboard", async () => {
    const user = userEvent.setup()
    await open(
      deck("jp", {
        leader: null,
        side: [
          { intId: 1001, count: 1 },
          { intId: 2001, count: 1 },
        ],
      }),
    )
    const detail = await screen.findByRole("region", { name: "Details" })
    const [printing] = within(detail).getAllByRole<HTMLSelectElement>("combobox", {
      name: /^Printing/,
    })
    if (printing === undefined) throw new Error("Expected a printing selector")
    const printingLabel = printing.getAttribute("aria-label") ?? ""
    await user.selectOptions(printing, "High-end (automatic)")
    await user.click(screen.getByRole("radio", { name: "Chosen shops" }))
    const pricing = screen.getByRole("region", { name: "Pricing" })
    await user.click(within(pricing).getByRole("button", { name: "Shop B" }))
    expect(total()).toHaveTextContent("￥1,100")

    await user.click(screen.getByRole("switch", { name: "Also price the maybeboard" }))
    await waitFor(() => {
      expect(total()).toHaveTextContent("￥1,200")
    })
    expect(total()).toHaveTextContent("1 cards missing or short")
    expect(requests.filter((key) => key === LATEST.sd01)).toHaveLength(1)
    expect(screen.getByRole("combobox", { name: printingLabel })).toHaveDisplayValue(
      "High-end (automatic)",
    )
    expect(
      within(screen.getByRole("region", { name: "Pricing" })).getByRole("button", {
        name: "Shop B",
      }),
    ).toHaveAttribute("aria-pressed", "false")
  }, 30_000)

  it("keeps the main quote in place when the prefetched maybeboard shard fails", async () => {
    const user = userEvent.setup()
    failedShard = LATEST.sd01
    await open(deck("jp", { leader: null, side: [{ intId: 2001, count: 1 }] }))
    const original = await screen.findByRole("region", { name: "Total" })
    expect(original).toHaveTextContent("￥1,050")
    await user.click(screen.getByRole("switch", { name: "Also price the maybeboard" }))
    expect(await screen.findByText(/Maybeboard prices could not be loaded/)).toBeVisible()
    expect(total()).toBe(original)
    await user.click(screen.getByRole("button", { name: "Retry" }))
    await waitFor(() => {
      expect(total()).toHaveTextContent("￥1,550")
    })
    expect(total()).toBe(original)
  })

  it("counts printings absent from the snapshot as missing", async () => {
    await open(deck("jp", { leader: null, main: [{ intId: 999_999, count: 2 }] }))
    expect(await screen.findByRole("region", { name: "Total" })).toHaveTextContent(
      "2 cards missing or short",
    )
    expect(
      within(screen.getByRole("region", { name: "Cards left out of the total" })).getByText(
        "Unknown printing (ID 999999)",
      ),
    ).toBeVisible()
  })

  it("offers no pricing controls and requests no prices when card prices are disabled", async () => {
    setPricePrefs({ enabled: false })
    await open(deck("jp"))
    expect(await screen.findByText("Card prices are turned off in the settings.")).toBeVisible()
    expect(screen.queryByRole("button", { name: "Read" })).toBeNull()
    expect(requests).toEqual([])
  })

  it("exports the shown quote as CSV with product links", async () => {
    const user = userEvent.setup()
    let exported: Blob | undefined
    vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
      exported = blob as Blob
      return "blob:test"
    })
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined)
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => undefined)
    await open(deck("jp"))
    await user.click(await screen.findByRole("button", { name: "Export CSV" }, { timeout: 25_000 }))
    const bytes = new Uint8Array(await (exported as Blob).arrayBuffer())
    // The byte-order mark lets spreadsheet apps read the file as UTF-8.
    expect([...bytes.slice(0, 3)]).toEqual([0xef, 0xbb, 0xbf])
    const [header, ...rows] = new TextDecoder().decode(bytes).trim().split("\r\n")
    expect(header).toBe("Section,Card,Card no.,Rarity,Shop,Condition,Price,Qty,Subtotal,Note,Link")
    expect(rows).toContainEqual(expect.stringContaining("https://shop-a.example/items/12"))
    expect(rows.at(-1)).toBe("Total,,,,,,,,1550,,")
    vi.restoreAllMocks()
  }, 60_000)

  it("refuses an English deck without asking for prices", async () => {
    await open(deck("en"))
    expect(await screen.findByRole("alert")).toHaveTextContent("Prices cover Japanese decks only.")
    expect(requests).toEqual([])
  })

  it("offers a lower condition for a card the accepted ones lack, and counts it once chosen", async () => {
    const user = userEvent.setup()
    await open(
      deck("jp", {
        main: [
          { intId: 1001, count: 2 },
          { intId: 1003, count: 2 },
        ],
      }),
    )
    await waitFor(
      () => {
        expect(total()).toHaveTextContent("2 cards missing or short")
      },
      { timeout: 25_000 },
    )
    const details = screen.getByRole("region", { name: "Details" })
    expect(within(details).getByText(/Shop A has B at ￥40/)).toBeVisible()
    await user.click(within(details).getByRole("button", { name: "Use this condition" }))
    expect(total()).toHaveTextContent("￥780")
    expect(total()).toHaveTextContent("2 cards in a lower condition")
    expect(within(details).getByText("Using B for this card")).toBeVisible()
    await user.click(screen.getByRole("radio", { name: "Chosen shops" }))
    const pricing = screen.getByRole("region", { name: "Pricing" })
    await user.click(within(pricing).getByRole("button", { name: "Shop A" }))
    expect(within(details).getByText("Also allowing B for this card")).toBeVisible()
    await user.click(within(details).getByRole("button", { name: "Undo" }))
    expect(within(details).queryByRole("button", { name: "Use this condition" })).toBeNull()
    await user.click(screen.getByRole("radio", { name: "Cheapest combination" }))
    expect(total()).toHaveTextContent("2 cards missing or short")
  }, 60_000)

  it("excludes, deletes and restores cards, kept per deck code", async () => {
    const user = userEvent.setup()
    const code = deck("jp", { leader: null, side: [{ intId: 2001, count: 1 }] })
    const view = await open(code)
    await screen.findByRole("region", { name: "Total" })
    await user.click(screen.getByRole("switch", { name: "Also price the maybeboard" }))
    await waitFor(
      () => {
        expect(total()).toHaveTextContent("￥1,550")
      },
      { timeout: 25_000 },
    )
    const details = screen.getByRole("region", { name: "Details" })
    const sideRow = within(details)
      .getByText(/^Maybeboard ·/)
      .closest("li") as HTMLElement
    await user.click(within(sideRow).getByRole("button", { name: /^Remove/ }))
    expect(total()).toHaveTextContent("￥1,050")
    expect(within(sideRow).getByText("Removed from the total")).toBeVisible()
    expect(screen.getByText(/1 cards excluded, 0 cards deleted/)).toBeVisible()
    await user.click(within(sideRow).getByRole("button", { name: "Delete" }))
    expect(within(details).queryByText(/^Maybeboard ·/)).toBeNull()
    expect(screen.getByText(/0 cards excluded, 1 cards deleted/)).toBeVisible()

    // A different representation of the same code must see the same saved edits.
    view.unmount()
    await open(encodeURIComponent("https://deck.example/decks/import?d=" + code))
    expect(
      await screen.findByText(/0 cards excluded, 1 cards deleted/, {}, { timeout: 25_000 }),
    ).toBeVisible()
    await user.click(screen.getByRole("button", { name: "Restore all" }))
    expect(screen.queryByText(/cards deleted/)).toBeNull()
    await user.click(screen.getByRole("switch", { name: "Also price the maybeboard" }))
    await waitFor(() => {
      expect(total()).toHaveTextContent("￥1,550")
    })
  }, 60_000)

  it("shows a chosen printing's price under its menu, not cut off inside it", async () => {
    const user = userEvent.setup()
    await open(deck("jp"))
    await waitFor(
      () => {
        expect(total()).toHaveTextContent("￥1,550")
      },
      { timeout: 25_000 },
    )
    const details = screen.getByRole("region", { name: "Details" })
    const printing = within(details)
      .getAllByRole<HTMLSelectElement>("combobox", { name: /^Printing/ })
      .find((select) => within(select).queryByRole("option", { name: /^BP01-002a .* · / }))
    if (printing === undefined) throw new Error("Expected the alternate printing in a selector")
    await user.selectOptions(printing, String(1102))
    expect(printing).toHaveDisplayValue(/^BP01-002a [^·]*$/)
    expect(within(details).getByText("This printing: ￥900~")).toBeVisible()
  }, 60_000)
})
