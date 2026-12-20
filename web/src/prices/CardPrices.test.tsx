import { act, cleanup, fireEvent, render, renderHook, screen, within } from "@testing-library/react"
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest"

import { createI18n } from "../i18n"
import { DEFAULT_PREFS, prefsStore } from "../settings"
import { CardPrices } from "./CardPrices"
import { historyMonths, japanDays } from "./compare"
import { setPricePrefs } from "./prefs"
import { PriceSettings } from "./PriceSettings"
import { usePriceIndex } from "./usePriceIndex"

const INDEX = "v1/index.json"
const NOW = Date.parse("2026-02-28T15:00:00Z")
const LATEST = `v1/latest/demo.${"a".repeat(64)}.json`
const NEXT_LATEST = `v1/latest/demo.${"e".repeat(64)}.json`
const SHOPS = `v1/shops.${"b".repeat(64)}.json`
const MONTHS = historyMonths(japanDays(NOW, 180))
const MONTH_KEYS = Object.fromEntries(
  MONTHS.map((month) => [month, `v1/history/demo/${month}.${"c".repeat(64)}.json`]),
)

const baseOffer = {
  listing_id: 1,
  shop: "shop-a",
  condition_group: "a",
  condition_native: "",
  variant: "",
  item_id: null,
  price: 1200,
  available: true,
  stock: 2,
  stock_precision: "exact",
  confirmed_at: "2026-02-28T14:00:00Z",
}

const shops = {
  format: "sve-price/shops@1",
  shops: Object.fromEntries(
    ["shop-a", "shop-b"].map((name) => [
      name,
      {
        name,
        home_url: `https://${name}.example/`,
        currency: "JPY",
        stock_note: name === "shop-b" ? "lower_bound" : "exact",
        product_url_template: null,
        search_url_template: null,
      },
    ]),
  ),
}

const latest = {
  format: "sve-price/latest@1",
  owner: "demo",
  printings: {
    "21": {
      card_no: "DEMO-001",
      variant_key: "",
      offers: [
        baseOffer,
        {
          ...baseOffer,
          listing_id: 2,
          shop: "shop-b",
          price: 1800,
          confirmed_at: "2026-02-28T11:00:00Z",
        },
        { ...baseOffer, listing_id: 3, variant: "sealed+damaged+sample", price: 300 },
        { ...baseOffer, listing_id: 4, condition_group: "graded:psa:10", price: 7200 },
        { ...baseOffer, listing_id: 5, condition_group: "graded:bgs:9.5", price: 6000 },
        { ...baseOffer, listing_id: 6, price: null, available: false, stock: 0 },
        { ...baseOffer, listing_id: 7, price: null },
      ],
    },
  },
}

function index(withdrawn = false) {
  return {
    format: "sve-price/index@1",
    generation: withdrawn ? 2 : 1,
    catalog_data_version: "fixture",
    shops: SHOPS,
    families: { demo: { latest: withdrawn ? NEXT_LATEST : LATEST, history: MONTH_KEYS } },
    shop_status: {
      "shop-a": { status: withdrawn ? "withdrawn" : "ok", stale_after_hours: 13 },
      "shop-b": { status: "ok", stale_after_hours: 13 },
    },
  }
}

function history(month: string) {
  const series = (shop: string, price: number) => ({
    shop,
    condition_group: "a",
    variant: "",
    first_day: month + (month === "2026-01" ? "-31" : "-01"),
    open: [price],
    high: [price],
    low: [price],
    close: [price],
    covered_hours: [0],
    in_stock_hours: [0],
    low_in_stock: [price],
  })
  return {
    format: "sve-price/history@1",
    owner: "demo",
    month,
    printings: {
      "21": [
        series("shop-a", 1200),
        series("shop-b", 1800),
        {
          ...series("shop-a", 850),
          condition_group: "unknown",
          condition_native: "合成標示 A",
        },
        {
          ...series("shop-a", 2000),
          condition_group: "unknown",
          condition_native: "合成標示 B",
        },
      ],
    },
  }
}

const pending = () => {
  let finish: (response: Response) => void = () => {
    throw new Error("Uninitialised test response")
  }
  const response = new Promise<Response>((resolve) => {
    finish = resolve
  })
  return {
    response,
    finish: (value: unknown) => {
      finish(Response.json(value))
    },
  }
}

function api() {
  const overrides = new Map<string, () => Promise<Response>>()
  const read = vi.fn((url: string, _options: RequestInit) => {
    const key = url.slice("/prices-private/".length)
    const override = overrides.get(key)
    if (override) return override()
    if (key === INDEX) return Promise.resolve(Response.json(index()))
    if (key === SHOPS) return Promise.resolve(Response.json(shops))
    if (key === LATEST) return Promise.resolve(Response.json(latest))
    const month = MONTHS.find((month) => MONTH_KEYS[month] === key)
    if (month) return Promise.resolve(Response.json(history(month)))
    return Promise.resolve(new Response(null, { status: 404 }))
  })
  vi.stubGlobal("fetch", read)
  return { overrides, read }
}

let observe: IntersectionObserverCallback | undefined
class Observer {
  constructor(callback: IntersectionObserverCallback) {
    observe = callback
  }
  observe() {}
  disconnect() {}
}

async function update(work: () => void) {
  await act(async () => {
    work()
    await Promise.resolve()
  })
}

async function intersect() {
  await update(() => {
    observe?.([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver)
  })
}

const props = {
  cardId: "c:demo",
  family: "demo",
  intId: 21,
  catalogVersion: "fixture",
  position: "afterLinks",
} as const

function priceSectionHeight(section: HTMLElement, initialHeight: number) {
  let naturalHeight = initialHeight
  vi.spyOn(section, "getBoundingClientRect").mockImplementation(() =>
    DOMRect.fromRect({
      height: Math.max(naturalHeight, Number.parseFloat(section.style.minHeight) || 0),
    }),
  )
  return (height: number) => {
    naturalHeight = height
  }
}

beforeAll(async () => {
  await createI18n("en")
})

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(NOW)
  vi.stubGlobal("IntersectionObserver", Observer)
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible")
  prefsStore.set({ uiLanguage: "en", extensions: {} })
})

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  prefsStore.set(DEFAULT_PREFS)
  observe = undefined
})

describe("card prices", () => {
  it("revalidates before the first display, loads on intersection, and expands history on demand", async () => {
    const { overrides, read } = api()
    const firstIndex = pending()
    overrides.set(INDEX, () => firstIndex.response)
    render(<CardPrices {...props} />)
    expect(read).not.toHaveBeenCalled()
    await intersect()
    expect(read).toHaveBeenCalledWith(
      `/prices-private/${INDEX}`,
      expect.objectContaining({ cache: "no-cache", redirect: "error" }),
    )
    expect(read).toHaveBeenCalledTimes(1)
    expect(screen.queryByText(/1,200/)).toBeNull()
    await update(() => {
      firstIndex.finish(index())
    })
    const expand = screen.getByRole("button", { name: "Show details" })
    expect(expand).toHaveAccessibleDescription(
      /Lowest in stock.*1,200.*shop-a.*Confirmed 1 hour ago/,
    )
    expect(within(expand).getByText("Confirmed 1 hour ago")).toHaveAttribute(
      "datetime",
      baseOffer.confirmed_at,
    )
    expect(expand).toHaveTextContent("1,200")
    const historyRequests = () => read.mock.calls.filter(([url]) => url.includes("/history/"))
    expect(historyRequests()).toHaveLength(0)
    await update(() => {
      fireEvent.click(expand)
    })
    expect(historyRequests().map(([url]) => url.split("/").at(-1)?.slice(0, 7))).toEqual([
      "2026-01",
      "2026-02",
      "2026-03",
    ])
    expect(screen.getByRole("img", { name: /Price history/ })).toBeVisible()
    const condition = within(screen.getByRole("group", { name: "Condition" }))
    expect(condition.getByRole("button", { name: "A", pressed: true })).toBeVisible()
    expect(condition.getByRole("button", { name: "Graded PSA 10", pressed: false })).toBeVisible()
    expect(condition.getByRole("button", { name: "Graded BGS 9.5", pressed: false })).toBeVisible()
    expect(condition.queryByRole("button", { name: "B" })).toBeNull()
    const table = screen.getByRole("table", { name: "Card prices" })
    expect(
      within(table).getByRole("columnheader", { name: "Last confirmed Japan time" }),
    ).toBeVisible()
    const lowerBound = within(table).getByRole("row", { name: /shop-b/ })
    expect(within(lowerBound).getByRole("cell", { name: "2+" })).toBeVisible()
    expect(within(table).getByRole("cell", { name: "Price pending" })).toBeVisible()
    expect(within(table).queryByText(/[¥￥]0/)).toBeNull()
    const soldOut = within(table).getByRole("row", { name: /Sold out/ })
    expect(within(soldOut).getAllByRole("cell")[1]).toHaveTextContent("Sold out")

    expect(within(screen.getByRole("table", { name: "Card prices" })).queryByText(/300/)).toBeNull()
    await update(() => {
      fireEvent.click(screen.getByText("Other product variants", { selector: "summary" }))
    })
    expect(screen.getByText("Sealed, Damaged, sample")).toBeVisible()
    await update(() => {
      fireEvent.click(screen.getByRole("radio", { name: "90 days" }))
    })
    expect(historyRequests()).toHaveLength(4)
    await update(() => {
      fireEvent.click(screen.getByRole("radio", { name: "180 days" }))
    })
    expect(historyRequests()).toHaveLength(7)
    await update(() => {
      fireEvent.click(screen.getByRole("radio", { name: "30 days" }))
    })
    expect(historyRequests()).toHaveLength(7)

    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: /^shop-a$/ }))
    })
    expect(screen.getByRole("button", { name: /^shop-a$/ })).toHaveAttribute(
      "aria-pressed",
      "false",
    )
    await update(() => {
      setPricePrefs({ hiddenShops: ["shop-a"] })
    })
    expect(screen.getByRole("button", { name: "Hide details" })).toHaveTextContent("1,800")
    expect(screen.getByRole("button", { name: "Hide details" })).toHaveTextContent(
      "Confirmed 4 hours ago",
    )
    expect(screen.queryByRole("rowheader", { name: "shop-a" })).toBeNull()
  })

  it("renders two unclassified traces under one shop legend", async () => {
    api()
    render(<CardPrices {...props} />)
    await intersect()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Unclassified", pressed: false }))
    })
    expect(screen.getByRole("button", { name: "Unclassified", pressed: true })).toBeVisible()
    expect(screen.getByRole("button", { name: "A", pressed: false })).toBeVisible()
    expect(screen.getByRole("button", { name: "Hide details" }).querySelector("time")).toBeNull()
    const chart = screen.getByRole("img", { name: /Price history/ })
    const paths = chart.querySelectorAll("g > path")
    expect(paths).toHaveLength(3)
    for (const path of paths) expect(path.getAttribute("d")).toMatch(/^M\d+(?:\.\d+)?,\d/)
    expect(chart.querySelector('path[stroke-dasharray="4 2"]')).not.toBeNull()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: /^shop-a$/ }))
    })
    expect(screen.queryByRole("img", { name: /Price history/ })).toBeNull()
  })

  it("drops a withdrawn shop and waits for a new generation's latest without reusing the old content", async () => {
    const { overrides } = api()
    const next = pending()
    overrides.set(NEXT_LATEST, () => next.response)
    render(<CardPrices {...props} />)
    await intersect()
    expect(screen.getByRole("button", { name: "Show details" })).toHaveTextContent("shop-a")
    overrides.set(INDEX, () => Promise.resolve(Response.json(index(true))))
    await update(() => {
      document.dispatchEvent(new Event("visibilitychange"))
    })
    expect(screen.queryByText("shop-a")).toBeNull()
    expect(screen.getByText("Loading prices…")).toBeVisible()
    await update(() => {
      next.finish(latest)
    })
    expect(screen.getByRole("button", { name: "Show details" })).toHaveTextContent("shop-b")
  })

  it("updates the lowest price at an offer's stale deadline and keeps that offer in the table", async () => {
    const { overrides } = api()
    const printing = latest.printings["21"]
    const confirmed = new Date(NOW - 13 * 3_600_000 + 1_000).toISOString()
    overrides.set(LATEST, () =>
      Promise.resolve(
        Response.json({
          ...latest,
          printings: {
            "21": {
              ...printing,
              offers: printing.offers.map((offer) =>
                offer.listing_id === baseOffer.listing_id
                  ? { ...offer, confirmed_at: confirmed }
                  : offer,
              ),
            },
          },
        }),
      ),
    )
    render(<CardPrices {...props} />)
    await intersect()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    const summary = screen.getByRole("button", { name: "Hide details" })
    expect(summary).toHaveTextContent("1,200")
    await update(() => {
      vi.advanceTimersByTime(1_001)
    })
    expect(summary).toHaveTextContent("1,800")
    const table = screen.getByRole("table", { name: "Card prices" })
    const staleOffer = within(table).getByRole("row", { name: /shop-a.*1,200/ })
    expect(staleOffer).toHaveTextContent("May be out of date")
  })

  it.each([
    { file: "latest", key: LATEST, value: latest },
    { file: "shops", key: SHOPS, value: shops },
    { file: "history", key: MONTH_KEYS["2026-03"] ?? "", value: history("2026-03") },
  ])("revalidates invalid $file data after refreshing the index", async ({ key, value }) => {
    const { overrides, read } = api()
    overrides.set(key, () => Promise.resolve(Response.json({})))
    render(<CardPrices {...props} />)
    await intersect()
    const expand = screen.queryByRole("button", { name: "Show details" })
    if (expand !== null) {
      await update(() => {
        fireEvent.click(expand)
      })
    }
    const refreshed = pending()
    overrides.set(INDEX, () => refreshed.response)
    overrides.set(key, () => Promise.resolve(Response.json(value)))
    const beforeRetry = read.mock.calls.length
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Retry" }))
    })
    expect(read.mock.calls.slice(beforeRetry)).toEqual([
      [`/prices-private/${INDEX}`, expect.objectContaining({ cache: "no-cache" })],
    ])
    await update(() => {
      refreshed.finish(index())
    })
    expect(read).toHaveBeenLastCalledWith(
      `/prices-private/${key}`,
      expect.objectContaining({ cache: "no-cache" }),
    )
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull()
    expect(screen.getByRole("button", { name: /^(Show|Hide) details$/ })).toHaveTextContent("1,200")
  })

  it("uses the refreshed index's replacement for an invalid shard", async () => {
    const { overrides, read } = api()
    overrides.set(LATEST, () => Promise.resolve(Response.json({})))
    render(<CardPrices {...props} />)
    await intersect()

    overrides.set(INDEX, () => Promise.resolve(Response.json(index(true))))
    overrides.set(NEXT_LATEST, () => Promise.resolve(Response.json(latest)))
    const beforeRetry = read.mock.calls.length
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Retry" }))
    })
    expect(read.mock.calls.slice(beforeRetry).map(([url]) => url)).toEqual([
      `/prices-private/${INDEX}`,
      `/prices-private/${NEXT_LATEST}`,
    ])
    expect(screen.getByRole("button", { name: "Show details" })).toHaveTextContent("1,800")
  })

  it("rejects a latest reply that outlived its timeout while the page was frozen", async () => {
    const { overrides } = api()
    const late = pending()
    overrides.set(LATEST, () => late.response)
    render(<CardPrices {...props} />)
    await intersect()
    vi.setSystemTime(NOW + 15_001)
    await update(() => {
      late.finish(latest)
    })
    expect(screen.getByRole("button", { name: "Retry" })).toBeVisible()
    expect(screen.queryByText("1,200", { exact: false })).toBeNull()
  })

  it("keeps a shop hidden in the legend across a new generation", async () => {
    const { overrides } = api()
    render(<CardPrices {...props} />)
    await intersect()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: /^shop-b$/ }))
    })
    overrides.set(NEXT_LATEST, () => Promise.resolve(Response.json(latest)))
    overrides.set(INDEX, () => Promise.resolve(Response.json(index(true))))
    await update(() => {
      document.dispatchEvent(new Event("visibilitychange"))
    })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(screen.getByRole("button", { name: /^shop-b$/ })).toHaveAttribute(
      "aria-pressed",
      "false",
    )
  })

  it("keeps the section open on a printing switch instead of folding it back to its heading", async () => {
    api()
    const view = render(<CardPrices {...props} />)
    await intersect()
    await update(() => undefined)
    expect(screen.getByRole("button", { name: "Show details" })).toHaveTextContent("1,200")
    // Without another intersection the next printing's panel takes the place of the old one.
    observe = undefined
    view.rerender(<CardPrices {...props} intId={22} />)
    await update(() => undefined)
    expect(screen.getByRole("button", { name: "Show details" })).not.toHaveTextContent("1,200")
  })

  it("opens the next printing's panel the way the reader left it", async () => {
    api()
    const view = render(<CardPrices {...props} />)
    await intersect()
    await update(() => undefined)
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    view.rerender(<CardPrices {...props} intId={22} />)
    await update(() => undefined)
    expect(screen.getByRole("button", { name: "Hide details" })).toHaveAttribute(
      "aria-expanded",
      "true",
    )
  })

  it("keeps the block's height while the next printing's prices load", async () => {
    const { overrides } = api()
    const view = render(<CardPrices {...props} />)
    const section = screen.getByRole("region", { name: "Card prices" })
    const resizeContent = priceSectionHeight(section, 114)
    await intersect()
    await update(() => undefined)
    const waiting = pending()
    overrides.set(LATEST, () => waiting.response)
    resizeContent(63)
    view.rerender(<CardPrices {...props} intId={22} />)
    await update(() => undefined)
    expect(screen.getByRole("status")).toHaveTextContent("Loading")
    expect(section.getBoundingClientRect().height).toBe(114)
    resizeContent(94)
    await update(() => {
      waiting.finish(latest)
    })
    expect(screen.getByRole("button", { name: "Show details" })).toBeVisible()
    expect(section.getBoundingClientRect().height).toBe(94)
  })

  it("keeps the expanded block's height while the next printing's history arrives", async () => {
    const { overrides } = api()
    const view = render(<CardPrices {...props} />)
    const section = screen.getByRole("region", { name: "Card prices" })
    const resizeContent = priceSectionHeight(section, 576)
    await intersect()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    const waiting = pending()
    const month = "2026-02"
    overrides.set(MONTH_KEYS[month] ?? "", () => waiting.response)
    resizeContent(294)
    view.rerender(<CardPrices {...props} intId={22} />)
    await update(() => undefined)
    expect(screen.getByRole("button", { name: "Hide details" })).toBeVisible()
    expect(screen.getByRole("status")).toHaveTextContent("Loading")
    expect(section.getBoundingClientRect().height).toBe(576)
    resizeContent(416)
    await update(() => {
      const result = history(month)
      waiting.finish({ ...result, printings: { "22": result.printings["21"] } })
    })
    expect(section.getBoundingClientRect().height).toBe(416)
  })

  it("waits for the price section to come into view again after opening a different card", async () => {
    const { read } = api()
    const view = render(<CardPrices {...props} />)
    await intersect()
    await update(() => {
      fireEvent.click(screen.getByRole("button", { name: "Show details" }))
    })
    expect(screen.getByRole("button", { name: "Hide details" })).toBeVisible()
    read.mockClear()

    view.rerender(<CardPrices {...props} cardId="c:other" intId={22} />)
    await update(() => undefined)
    expect(screen.getByRole("region", { name: "Card prices" })).toBeVisible()
    expect(screen.queryByRole("button", { name: "Show details" })).toBeNull()
    expect(read).not.toHaveBeenCalled()

    await intersect()
    expect(screen.getByRole("button", { name: "Show details" })).toBeVisible()
  })

  it("cancels the displayed printing's pending prices as soon as a switch starts", async () => {
    const { overrides, read } = api()
    const oldPrices = pending()
    overrides.set(LATEST, () => oldPrices.response)
    const view = render(<CardPrices {...props} />)
    await intersect()
    const request = read.mock.calls.find(([url]) => url.endsWith(LATEST))?.[1].signal
    expect(request?.aborted).toBe(false)

    view.rerender(<CardPrices {...props} pending />)
    expect(request?.aborted).toBe(true)
    expect(screen.getByRole("region", { name: "Card prices" })).toBeVisible()
    await update(() => {
      oldPrices.finish(latest)
    })
    expect(screen.queryByRole("button", { name: "Show details" })).toBeNull()
  })

  it("cancels the request on a printing switch or a total switch-off and ignores late replies", async () => {
    const { overrides, read } = api()
    const waiting = pending()
    overrides.set(LATEST, () => waiting.response)
    const view = render(<CardPrices {...props} />)
    await intersect()
    const old = read.mock.calls.find(([url]) => url.endsWith(LATEST))?.[1].signal
    expect(old?.aborted).toBe(false)
    view.rerender(<CardPrices {...props} intId={22} />)
    expect(old?.aborted).toBe(true)
    await intersect()
    await update(() => {
      setPricePrefs({ enabled: false })
    })
    await update(() => {
      waiting.finish(latest)
    })
    expect(screen.queryByRole("region", { name: "Card prices" })).toBeNull()
    const count = read.mock.calls.length
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600_000)
    })
    expect(read).toHaveBeenCalledTimes(count)
  })
})

describe("price display deadline", () => {
  it("expires despite the wall clock moving backwards after a successful revalidation", async () => {
    const { overrides } = api()
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    expect(result.current.index?.generation).toBe(1)

    vi.setSystemTime(NOW - 3_600_000)
    const blocked = pending()
    overrides.set(INDEX, () => blocked.response)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(599_999)
    })
    expect(result.current.index?.generation).toBe(1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(result.current.index).toBeUndefined()
    expect(result.current.unavailable).toBe(true)
  })

  it("requires a new successful revalidation once the display has expired", async () => {
    const { overrides } = api()
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    const blocked = pending()
    overrides.set(INDEX, () => blocked.response)

    vi.setSystemTime(NOW + 600_001)
    await update(() => {
      window.dispatchEvent(new Event("pageshow"))
    })
    expect(result.current.unavailable).toBe(true)
    vi.setSystemTime(NOW + 1_000)
    await update(() => {
      window.dispatchEvent(new Event("pageshow"))
    })
    expect(result.current.unavailable).toBe(true)
    expect(result.current.index).toBeUndefined()

    await update(() => {
      blocked.finish(index(true))
    })
    expect(result.current.index?.generation).toBe(2)
  })

  it("expires independently while a background revalidation is still pending", async () => {
    const { overrides, read } = api()
    const timeout = vi.spyOn(AbortSignal, "timeout")
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    expect(result.current.index?.generation).toBe(1)
    expect(timeout).toHaveBeenCalledWith(15_000)
    const blocked = pending()
    overrides.set(INDEX, () => blocked.response)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(599_999)
    })
    expect(read).toHaveBeenCalledTimes(2)
    expect(result.current.index?.generation).toBe(1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(result.current.unavailable).toBe(true)
    expect(result.current.index).toBeUndefined()
  })

  it("checks an elapsed deadline on resume before a new index can reopen the display", async () => {
    const { overrides, read } = api()
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    expect(result.current.index?.generation).toBe(1)
    const blocked = pending()
    overrides.set(INDEX, () => blocked.response)
    vi.setSystemTime(NOW + 600_001)
    await update(() => {
      window.dispatchEvent(new Event("pageshow"))
    })
    expect(result.current.index).toBeUndefined()
    expect(result.current.unavailable).toBe(true)
    expect(read).toHaveBeenCalledTimes(2)
    await update(() => {
      blocked.finish(index(true))
    })
    expect(result.current.index?.generation).toBe(2)
    expect(result.current.unavailable).toBe(false)
  })

  it("marks an interrupted revalidation, then hides prices once the last success expires", async () => {
    const { overrides } = api()
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    overrides.set(INDEX, () => Promise.resolve(new Response(null, { status: 503 })))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(300_000)
    })
    expect(result.current.interrupted).toBe(true)
    expect(result.current.index?.generation).toBe(1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(300_000)
    })
    expect(result.current.index).toBeUndefined()
  })
})

describe("price display deadline across clock and page suspension", () => {
  async function loaded() {
    const server = api()
    const { result } = renderHook(usePriceIndex)
    await act(async () => {
      await Promise.resolve()
    })
    expect(result.current.index?.generation).toBe(1)
    return { ...server, result }
  }

  it("restarts a request that outlived its timeout in a frozen page and ignores its late reply", async () => {
    const { overrides, read, result } = await loaded()
    const frozen = pending()
    overrides.set(INDEX, () => frozen.response)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(300_000)
    })
    expect(read).toHaveBeenCalledTimes(2)
    const fresh = pending()
    overrides.set(INDEX, () => fresh.response)
    vi.setSystemTime(NOW + 7_200_000)
    await update(() => {
      window.dispatchEvent(new Event("pageshow"))
    })
    expect(read).toHaveBeenCalledTimes(3)
    await update(() => {
      frozen.finish(index())
    })
    expect(result.current.index).toBeUndefined()
    await update(() => {
      fresh.finish(index(true))
    })
    expect(result.current.index?.generation).toBe(2)
  })

  it("does not count a reply that arrives after its timeout as a success", async () => {
    const { overrides } = api()
    const late = pending()
    overrides.set(INDEX, () => late.response)
    const { result } = renderHook(usePriceIndex)
    vi.setSystemTime(NOW + 7_200_000)
    await update(() => {
      late.finish(index())
    })
    expect(result.current.index).toBeUndefined()
    expect(result.current.unavailable).toBe(true)
  })

  it("expires when the clock runs slightly behind the timer", async () => {
    const { overrides, result } = await loaded()
    overrides.set(INDEX, () => pending().response)
    vi.setSystemTime(NOW - 1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600_002)
    })
    expect(result.current.index).toBeUndefined()
  })

  it("expires after a sleep that fires no visibility event", async () => {
    const { overrides, result } = await loaded()
    overrides.set(INDEX, () => pending().response)
    vi.setSystemTime(NOW + 7_200_000)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(15_000)
    })
    expect(result.current.index).toBeUndefined()
  })
})

it("uses the new default position for the old saved preference and lets the panel move both ways", async () => {
  api()
  prefsStore.set({ extensions: { cardPrices: { position: "below", hiddenShops: ["shop-b"] } } })
  render(
    <>
      <div aria-label="Top slot">
        <CardPrices {...props} position="above" />
      </div>
      <div aria-label="External links slot">
        <CardPrices {...props} />
      </div>
      <PriceSettings />
    </>,
  )
  const bottom = within(screen.getByLabelText("External links slot"))
  const top = within(screen.getByLabelText("Top slot"))
  expect(bottom.getByRole("region", { name: "Card prices" })).toBeVisible()
  expect(top.queryByRole("region")).toBeNull()
  expect(screen.getByRole("radio", { name: "Below external links" })).toBeChecked()
  await intersect()
  await update(() => {
    fireEvent.click(bottom.getByRole("button", { name: "Above the card name" }))
  })
  expect(top.getByRole("region", { name: "Card prices" })).toBeVisible()
  expect(bottom.queryByRole("region")).toBeNull()
  expect(screen.getByRole("radio", { name: "Above the card name" })).toBeChecked()
  await intersect()
  await update(() => {
    fireEvent.click(top.getByRole("button", { name: "Below external links" }))
  })
  expect(bottom.getByRole("region", { name: "Card prices" })).toBeVisible()
  expect(screen.getByRole("radio", { name: "Below external links" })).toBeChecked()
  expect(screen.getByRole("switch", { name: "shop-b" })).not.toBeChecked()
})

it("settings fetch no prices while disabled and reset defaults and shop selection", async () => {
  const { read } = api()
  setPricePrefs({ enabled: false, hiddenShops: ["shop-b"], position: "above" })
  render(<PriceSettings />)
  expect(read).not.toHaveBeenCalled()
  expect(screen.getByRole("switch", { name: "Show card prices" })).not.toBeChecked()
  expect(screen.getByRole("radio", { name: "Above the card name" })).toBeChecked()
  await update(() => {
    fireEvent.click(screen.getByRole("button", { name: "Reset price settings" }))
  })
  expect(screen.getByRole("switch", { name: "Show card prices" })).toBeChecked()
  expect(screen.getByRole("switch", { name: "shop-b" })).toBeChecked()
  expect(screen.getByRole("radio", { name: "Below external links" })).toBeChecked()
  expect(read.mock.calls.map(([url]) => url)).toEqual([
    `/prices-private/${INDEX}`,
    `/prices-private/${SHOPS}`,
  ])
  await update(() => {
    fireEvent.click(screen.getByRole("switch", { name: "shop-b" }))
  })
  expect(screen.getByRole("switch", { name: "shop-b" })).not.toBeChecked()
})
