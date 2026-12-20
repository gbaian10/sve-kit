import { fileURLToPath } from "node:url"

import { beforeAll, describe, expect, it, mock } from "bun:test"

import { directoryFetcher } from "../data/fetcher"
import { type CardData, loadCardData } from "../data/load"
import { readCardView } from "../reply/card"
import { encodeCustomId } from "../reply/custom-id"
import type { EmojiTable } from "../reply/emoji"
import type { ActionRow, Button, Reply } from "../reply/message"
import { replyToQuery, suggestCards } from "../respond"
import { spelledAlike, withoutNumber } from "../test-utils/cards"
import { boxOf, buttonsOf, refusalsOf } from "../test-utils/layout"
import {
  priceControlId,
  type PriceReply,
  priceReply,
  readPriceControl,
  replyLayout,
} from "./preview"
import { replyToPriceCommand, replyToPriceControl, replyToPriceQuery } from "./respond"

// web's committed synthetic snapshot, read the way the bot reads a local export root. Every
// quote, shop and price here is made up: the real ones are private and never reach a test.
const ROOT = fileURLToPath(new URL("../../../web/fixtures/snapshot", import.meta.url))
const BASE = "https://export.invalid/root"
const SITE = "https://site.invalid"

let data: CardData
beforeAll(async () => {
  data = await loadCardData(BASE, {
    fetch: directoryFetcher(BASE, ROOT),
    entry: "index",
  })
})

/** Every row of a preview: those among the quotes, then those that go last in its container. */
const rows = (reply: PriceReply): ActionRow[] => [
  ...reply.container.components.filter((item): item is ActionRow => item.type === 1),
  ...reply.components,
]
const buttons = (reply: PriceReply): Button[] =>
  rows(reply)
    .flatMap((row) => row.components)
    .filter((item) => item.type === 2)
const button = (reply: PriceReply, label: string): Button => {
  const found = buttons(reply).find((item) => item.label.includes(label))
  if (!found) throw new Error(`no button labelled ${label}`)
  return found
}

describe("several cards matching a price look-up", () => {
  /** The buttons of a card look-up's list that pick a card: not its languages. */
  const picks = (reply: Reply) =>
    buttonsOf(reply).filter((item) => item.custom_id?.startsWith("v3:show:"))

  it("are the box a card look-up lists them in, which has no languages to switch", async () => {
    const options = { siteUrl: SITE, userId: "123456789012345678" }
    const cards = await replyToQuery(data, "BP01-00", options)
    const priced = await replyToPriceQuery(data, "BP01-00", options)
    expect(priced.components).toEqual([])
    expect(priced.container.components.map((item) => item.type)).toEqual([10, 1, 1])
    expect(priced.container.components[0]).toEqual(boxOf(cards)?.components[0])
    // The same cards; the names read in the language the preview will.
    const numbers = (items: readonly Button[]) => items.map((item) => item.label.split(" · ")[1])
    expect(numbers(buttons(priced))).toEqual(numbers(picks(cards)))
    expect(buttons(priced).some((item) => item.custom_id?.includes("list"))).toBe(false)
  })

  it("are all listed up to nine, two to a row, and each opens its preview", async () => {
    const prices = await replyToPriceQuery(data, "l", { siteUrl: SITE })
    expect(rows(prices).map((row) => row.components.length)).toEqual([2, 2, 2, 1])
    const { custom_id: id } = button(prices, "Whelp")
    if (id === undefined) throw new Error("missing price control")
    const chosen = await replyToPriceControl(data, id, undefined)
    expect(chosen?.container.components[0]).toMatchObject({
      type: 10,
      content: "## Prototype Whelp",
    })
  })

  it("are the first row of ten or more, with the link to all of them", async () => {
    const cards = await replyToQuery(data, "Prototype", { siteUrl: SITE })
    const prices = await replyToPriceQuery(data, "Prototype", {
      siteUrl: SITE,
    })
    expect(prices.container.components[0]).toEqual(boxOf(cards)?.components[0])
    expect(rows(prices).map((row) => row.components.length)).toEqual([2, 1])
    expect(buttons(prices)[2]).toMatchObject({
      style: 5,
      url: `${SITE}/cards?q=Prototype&ed=en`,
    })
  })
})

describe("a name spelled the same on both printings", () => {
  it("is priced as the printing a card look-up opens for that reader", async () => {
    const alike = spelledAlike(data, "c:bp01-030", "zh-Hant")
    for (const [defaultLang, heading, number] of [
      ["en", "## Prototype Dragoon", "BP01EN-030"],
      ["ja", "## 試作の竜騎士", "BP01-030"],
      ["zh-Hant", "## 試作龍騎士\n-# 試作の竜騎士", "BP01-030"],
    ] as const) {
      const priced = await replyToPriceQuery(alike, "Prototype Dragoon", {
        defaultLang,
      })
      const [title, overview] = priced.container.components
      expect(title).toEqual({ type: 10, content: heading })
      expect(overview).toMatchObject({ type: 10, content: expect.stringContaining(`${number} ·`) })
      // The suggestion /sve-card offers for the name prices that same printing once picked.
      const [suggestion] = suggestCards(alike, "Prototype Dragoon", { defaultLang })
      expect(suggestion?.name).toBe(`${heading.slice(3).split("\n")[0] ?? ""} · ${number}`)
      const picked = await replyToPriceCommand(alike, suggestion?.value ?? "", { defaultLang })
      expect(picked).toEqual(priced)
    }
  })
})

describe("the value /sve-price is sent", () => {
  it("looks up an obsolete suggestion as text", async () => {
    const obsolete = "v2:show:1:ja:0:1:ja:0"
    const reply = await replyToPriceCommand(data, obsolete, { defaultLang: "en" })
    expect(reply.container.components).toEqual([
      { type: 10, content: `No card found for "${obsolete}"` },
    ])
  })

  it("asks to search again without reading quotes when a suggestion's printing is missing", async () => {
    const state = { intId: 999999, lang: "ja", face: 0 } as const
    const value = encodeCustomId({ action: "show", ...state, origin: state })
    const loadPrices = mock()
    const reply = await replyToPriceCommand(data, value, { defaultLang: "en", loadPrices })
    expect(reply.container.components).toEqual([
      { type: 10, content: "The card data has been updated. Please search again" },
    ])
    expect(loadPrices).not.toHaveBeenCalled()
  })
})

describe("a price preview", () => {
  const now = Date.now()
  const shop = {
    home_url: "https://example.invalid",
    product_url_template: "https://example.invalid/{item_id}",
    search_url_template: null,
    stock_note: "exact",
  } as const
  const status = { status: "ok", stale_after_hours: 13 } as const
  /** Shops a to z, named 卡店 A to 卡店 Z. */
  const SHOPS = Array.from("abcdefghijklmnopqrstuvwxyz")
  const offer = (
    id: number,
    at: string,
    price: number | null,
    condition = "a",
    available = true,
  ) => ({
    listing_id: id,
    item_id: String(id),
    shop: at,
    condition_group: condition,
    condition_native: "",
    variant: "",
    price,
    available,
    stock: 1,
    stock_precision: "exact" as const,
    confirmed_at: new Date(now).toISOString(),
  })
  type Quote = ReturnType<typeof offer>
  const sealed = (id: number, at: string, native = ""): Quote => ({
    ...offer(id, at, 900 + id, native === "" ? "a" : "unknown"),
    condition_native: native,
    variant: "sealed",
  })
  const few = [
    offer(1, "a", 1980),
    offer(2, "b", 12800, "b"),
    offer(3, "c", 1500, "a-", false),
    offer(4, "d", null),
    offer(5, "e", 30000, "graded:psa:10"),
  ]
  const loaded = (offers: readonly Quote[]) => ({
    checkedAt: now,
    book: {
      index: {
        generation: 1,
        catalog_data_version: data.dataVersion,
        shops: "",
        families: {},
        shop_status: Object.fromEntries(SHOPS.map((id) => [id, status])),
      },
      shops: Object.fromEntries(
        SHOPS.map((id) => [id, { ...shop, name: `卡店 ${id.toUpperCase()}` }]),
      ),
      printings: {
        "1002": { card_no: "BP01-002", variant_key: "", offers: [...offers] },
      },
    },
  })
  /** The rows among the quotes: the button for the other order, when there is one. */
  const rowsInside = (reply: PriceReply) =>
    reply.container.components.filter((part): part is ActionRow => part.type === 1)
  const sortButton = (reply: PriceReply): Button => {
    const found = rowsInside(reply)[0]?.components.find(
      (item): item is Button => item.type === 2 && item.custom_id !== undefined,
    )
    if (!found) throw new Error("the preview has no button to order its quotes")
    return found
  }
  interface Drawing {
    readonly emoji?: EmojiTable
    readonly offers?: readonly Quote[]
    readonly sort?: "shop"
    readonly shopOrder?: readonly string[]
  }
  /** The preview of a look-up; `sort: "shop"` presses its button for shop by shop. */
  const draw = async ({ emoji, offers = few, sort, shopOrder }: Drawing = {}) => {
    const options = {
      siteUrl: SITE,
      ...(emoji ? { emoji } : {}),
      ...(shopOrder ? { shopOrder } : {}),
      loadPrices: () => Promise.resolve(loaded(offers)),
    }
    const reply = await replyToPriceQuery(data, "BP01-002", options)
    if (sort === undefined) return reply
    const pressed = await replyToPriceControl(
      data,
      sortButton(reply).custom_id ?? "",
      undefined,
      options,
    )
    if (!pressed) throw new Error("the button did not redraw the preview")
    return pressed
  }
  const texts = (reply: PriceReply) =>
    reply.container.components.flatMap((part) => (part.type === 10 ? [part.content] : []))
  const quotes = (reply: PriceReply) => texts(reply).join("\n").split("-# 確認 ").length - 1
  /** The item ids of the quotes, in the order they are listed. */
  const listed = (reply: PriceReply) =>
    texts(reply)
      .join("\n")
      .split("\n")
      .filter((line) => line.startsWith("["))
      .map((line) => /\/(\d+)\)/u.exec(line)?.[1])
  /** Every component of the message, nested ones and a section's thumbnail included. */
  const count = (parts: readonly unknown[] | undefined): number =>
    (parts ?? []).reduce<number>((sum, part) => {
      const { components, accessory } = part as {
        components?: readonly unknown[]
        accessory?: unknown
      }
      return sum + 1 + count(components) + (accessory === undefined ? 0 : 1)
    }, 0)
  const GAP = { type: 14, divider: false, spacing: 1 } as const
  const GAP_LINE = `-# ${String.fromCodePoint(0x200b)}`
  const gapsOf = (reply: PriceReply) =>
    reply.container.components.filter((part) => part.type === 14 && part.divider === false)
  const trend = {
    type: 2,
    style: 5,
    label: "在 svekit 看走勢",
    url: `${SITE}/cards/BP01-002`,
  } as const
  const MORE = "-# 更多報價請到 svekit 卡片頁查看。"
  // One shop with every kind of quote and another with one, the two taking turns.
  const mixed = [
    offer(1, "a", 1180, "b"),
    offer(2, "b", 2450),
    offer(3, "a", 1480, "a-"),
    offer(4, "a", 2080),
    offer(5, "a", 1980),
    offer(6, "a", null),
    sealed(7, "a", "Sample B"),
    sealed(8, "a", "Sample A"),
  ]

  it("puts the link to the site in a row under the container, as a card reply does", async () => {
    const reply = await draw()
    expect(reply.outside).toHaveLength(1)
    expect(reply.outside?.[0]?.components[0]).toEqual(trend)
    // The printings stay with the quotes, inside.
    expect(reply.components.map((row) => row.components[0]?.type)).toEqual([3])
    const layout = replyLayout(reply)
    expect(layout.map((item) => item.type)).toEqual([17, 1])
  })

  it("gives when the quotes were read as a time Discord counts from, and each quote's own in Japan's", async () => {
    const reply = await draw()
    const overview = texts(reply)[1] ?? ""
    expect(overview.split("\n").at(-1)).toBe(
      `-# 日圓（JPY） · 日本時間（JST） · 重驗時間 <t:${String(Math.floor(now / 1000))}:R>`,
    )
    // A quote keeps the time its shop confirmed it, written out.
    const japan = new Intl.DateTimeFormat("sv-SE", {
      timeZone: "Asia/Tokyo",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    })
    expect(texts(reply).join("\n")).toContain(`-# 確認 ${japan.format(now).slice(5)}`)
    expect(texts(reply).slice(2).join("\n")).not.toContain("<t:")
  })

  it("offers the other order right after the last quote, inside the container", async () => {
    const reply = await draw({
      offers: [offer(1, "a", 1980), sealed(2, "b"), sealed(3, "c")],
    })
    expect(rowsInside(reply)).toEqual([
      {
        type: 1,
        components: [
          {
            type: 2,
            style: 2,
            label: "改依店家排列",
            custom_id: expect.stringMatching(/^price:s:v3:show:/u),
          },
        ],
      },
    ])
    const parts = reply.container.components
    const at = parts.findIndex((part) => part.type === 1)
    // After the other kinds of item, the last of the quotes; before the line and the
    // lowest prices of the other printings.
    expect(parts[at - 1]).toMatchObject({
      type: 10,
      content: expect.stringContaining("/3)"),
    })
    expect(parts[at + 1]).toEqual({ type: 14 })
    expect(parts[at + 2]).toMatchObject({
      type: 10,
      content: expect.stringMatching(/^\*\*其他版次最低價\*\*/u),
    })
    expect(parts).toHaveLength(at + 3)
    // What does not fit is said before it.
    const many = await draw({
      offers: Array.from({ length: 150 }, (_, index) => offer(index + 1, "a", 1000 + index)),
    })
    const row = many.container.components.findIndex((part) => part.type === 1)
    expect(many.container.components[row - 1]).toEqual({
      type: 10,
      content: MORE,
    })
    // One quote, or none, has no other order.
    expect(rowsInside(await draw({ offers: [offer(1, "a", 1980)] }))).toEqual([])
    expect(rowsInside(await draw({ offers: [] }))).toEqual([])
  })

  it("tells the quotes apart by colour: a badge for the condition, a mark for the stock", async () => {
    const uploaded: EmojiTable = { get: (base) => `<:${base}:1>` }
    const text = texts(await draw({ emoji: uploaded })).join("\n")
    expect(text).toContain(
      "[卡店 A](https://example.invalid/1) · <:cond_a:1> · **￥1,980** · 🟢 ×1",
    )
    expect(text).toContain(
      "[卡店 B](https://example.invalid/2) · <:cond_b:1> · **￥12,800** · 🟢 ×1",
    )
    // Who graded the card is not something a badge can say.
    expect(text).toContain(
      "[卡店 E](https://example.invalid/5) · <:cond_graded:1> PSA 10 · **￥30,000** · 🟢 ×1",
    )
    // Only a price that can be bought is bold.
    expect(text).toContain(
      "[卡店 C](https://example.invalid/3) · <:cond_a_minus:1> · ￥1,500 · 🔴 售完",
    )
    expect(text).toContain("[卡店 D](https://example.invalid/4) · <:cond_a:1> · ￥— · ⚪ 價格未定")
    expect(text).not.toContain("```")
    // Under each quote, when it was checked.
    expect(text).toMatch(/🟢 ×1\n-# 確認 \d\d-\d\d \d\d:\d\d/u)
  })

  it("writes the condition as text while its badge is not uploaded", async () => {
    const text = texts(await draw()).join("\n")
    expect(text).toContain("[卡店 A](https://example.invalid/1) · A · **￥1,980** · 🟢 ×1")
    expect(text).toContain("[卡店 C](https://example.invalid/3) · A- · ￥1,500 · 🔴 售完")
  })

  it("keeps the price column for a quote without a price, sold out or yet to be priced", async () => {
    const text = texts(
      await draw({
        offers: [offer(1, "a", 1980), offer(2, "b", null, "a", false)],
      }),
    ).join("\n")
    expect(text).toContain("[卡店 B](https://example.invalid/2) · A · ￥— · 🔴 售完")
    expect(texts(await draw()).join("\n")).toContain(
      "[卡店 D](https://example.invalid/4) · A · ￥— · ⚪ 價格未定",
    )
  })

  describe("as it opens, the cheapest way to buy first", () => {
    it("lists condition A in stock by price, then worse conditions however cheap", async () => {
      const reply = await draw({ offers: mixed })
      expect(texts(reply).join("\n")).toContain("**最低價 ￥1,980** · 卡店 A")
      // A by price over both shops; A- and B; the one without a price; the other kinds.
      expect(listed(reply)).toEqual(["5", "4", "2", "3", "1", "6", "8", "7"])
    })

    it("sets apart what is in stock in A, in another condition, unpriced, and sold out", async () => {
      const reply = await draw({
        offers: [
          offer(1, "a", null, "a", false),
          offer(2, "a", 900, "a-", false),
          offer(3, "b", 3000, "a", false),
          offer(4, "c", null),
          offer(5, "d", 500, "c"),
          offer(6, "d", 700, "b"),
          offer(7, "e", 2100),
          offer(8, "a", 2000),
          offer(9, "f", 100, "graded:psa:9"),
          offer(10, "f", 50, "unknown"),
        ],
      })
      // Sold out goes last: by condition, and the one without a price after the one with.
      expect(listed(reply)).toEqual(["8", "7", "6", "5", "10", "9", "4", "3", "1", "2"])
      expect(gapsOf(reply)).toEqual([GAP, GAP, GAP])
      // One text for each of the four, and no gap inside any.
      expect(
        texts(reply)
          .slice(2, 6)
          .map((text) => text.split("-# 確認 ").length - 1),
      ).toEqual([2, 4, 1, 3])
    })

    it("orders the other kinds of item the same way, under their heading", async () => {
      const reply = await draw({
        offers: [offer(1, "a", 1980), sealed(2, "b"), { ...sealed(3, "c"), available: false }],
      })
      const all = texts(reply)
      const heading = all.findIndex((text) => text.startsWith("**其他商品型態**"))
      expect(all[heading]).toContain("/2)")
      expect(all[heading + 1]).toContain("/3)")
      expect(gapsOf(reply)).toEqual([GAP])
    })
  })

  describe("shop by shop", () => {
    it("keeps a shop's quotes together, by condition and price, in the order of the price data", async () => {
      const reply = await draw({ offers: mixed, sort: "shop" })
      expect(listed(reply)).toEqual(["5", "4", "6", "3", "1", "2", "8", "7"])
      // The button now leads back, and the printings keep the order they were chosen in.
      expect(sortButton(reply)).toMatchObject({
        label: "改依價格排列",
        custom_id: expect.stringMatching(/^price:p:v3:show:/u),
      })
      const select = reply.components[0]?.components[0]
      expect(select?.type === 3 ? select.custom_id : "").toMatch(/^price:s:v3:print:/u)
    })

    it("lists the shops the settings name first, by name or id, then the rest as they come", async () => {
      const offers = [offer(1, "c", 1000), offer(2, "a", 1100), offer(3, "b", 1200)]
      expect(listed(await draw({ offers, sort: "shop" }))).toEqual(["1", "2", "3"])
      // A name the data does not have is passed over; letter case does not matter.
      const shopOrder = ["卡店 b", "No Such Shop", "A"]
      expect(listed(await draw({ offers, sort: "shop", shopOrder }))).toEqual(["3", "2", "1"])
      // Cheapest first pays no heed to it.
      expect(listed(await draw({ offers, shopOrder }))).toEqual(["1", "2", "3"])
    })

    it("leaves the smallest gap between shops, and none between the quotes of one", async () => {
      const reply = await draw({
        sort: "shop",
        offers: [
          offer(1, "a", 1980),
          offer(2, "a", 1500, "b"),
          offer(3, "b", 2100),
          offer(4, "c", 2200),
        ],
      })
      const parts = reply.container.components
      // Title, overview, a line, then shop, gap, shop, gap, shop.
      expect(parts.slice(2, 8).map((part) => part.type)).toEqual([14, 10, 14, 10, 14, 10])
      expect(parts[2]).toEqual({ type: 14 })
      expect(gapsOf(reply)).toEqual([GAP, GAP])
      const [first, second, third] = texts(reply).slice(2)
      expect(first?.split("\n")).toHaveLength(4)
      expect(first).toContain("/1)")
      expect(first).toContain("/2)")
      expect(second).toContain("/3)")
      expect(third).toContain("/4)")
      expect(texts(reply).join("\n")).not.toContain(GAP_LINE)
    })

    it("does the same for the other kinds of item, under their heading", async () => {
      const reply = await draw({
        sort: "shop",
        offers: [offer(1, "a", 1980), sealed(2, "b"), sealed(3, "b"), sealed(4, "c")],
      })
      expect(gapsOf(reply)).toEqual([GAP])
      const all = texts(reply)
      const heading = all.findIndex((text) => text.startsWith("**其他商品型態**"))
      // Both of shop B under the heading, shop C in the text after the gap.
      expect(all[heading]).toContain("/2)")
      expect(all[heading]).toContain("/3)")
      expect(all[heading + 1]).toContain("/4)")
    })

    it("falls back to a small empty line where the gaps would be too many components", async () => {
      const seen = new Set<boolean>()
      for (let shops = 2; shops <= 24; shops++) {
        const reply = await draw({
          sort: "shop",
          offers: SHOPS.slice(0, shops).map((id, index) => offer(index + 1, id, 1000 + index)),
        })
        const total = count(replyLayout(reply))
        expect(total).toBeLessThanOrEqual(40)
        const apart = gapsOf(reply).length > 0
        seen.add(apart)
        const text = texts(reply).join("\n")
        if (apart) {
          expect(gapsOf(reply)).toHaveLength(shops - 1)
          expect(text).not.toContain(GAP_LINE)
        } else {
          // Only when the separators did not fit: one text, the gaps as lines inside it.
          expect(total + 2 * (shops - 1)).toBeGreaterThan(40)
          expect(text.split(GAP_LINE)).toHaveLength(shops)
          expect(text).toContain(`\n${GAP_LINE}\n[卡店`)
        }
        expect(quotes(reply)).toBe(shops)
      }
      expect(seen).toEqual(new Set([true, false]))
    })

    it("counts the texts of all shops against the one limit, and never drops the lowest price", async () => {
      const offers = [
        ...Array.from({ length: 20 }, (_, index) => offer(index + 1, "a", 1000 + index)),
        ...Array.from({ length: 80 }, (_, index) => offer(index + 101, "b", 2000 + index)),
        offer(999, "c", 500),
      ]
      const reply = await draw({ sort: "shop", offers })
      // Shop A in full, as much of B as fits, and C, last, for its lowest price.
      expect(gapsOf(reply)).toEqual([GAP, GAP])
      expect(texts(reply)).toContain(MORE)
      expect(listed(reply).at(-1)).toBe("999")
      const total = texts(reply).reduce((sum, text) => sum + text.length, 0)
      expect(total).toBeLessThanOrEqual(4000)
      // Nearly all of the room is used: no quote that fits is left out.
      expect(total).toBeGreaterThan(3800)
    })
  })

  it("lists every quote while the text limit allows", async () => {
    const uploaded: EmojiTable = {
      get: (base) => `<:sve_${base}_1a2b3c4d:1234567890123456789>`,
    }
    const offers = Array.from({ length: 24 }, (_, index) =>
      offer(index + 1, SHOPS[index % 5] ?? "a", 1000 + index),
    )
    for (const sort of [undefined, "shop"] as const) {
      const reply = await draw({
        emoji: uploaded,
        offers,
        ...(sort ? { sort } : {}),
      })
      expect(quotes(reply)).toBe(24)
      expect(texts(reply)).not.toContain(MORE)
    }
  })

  it("says the quotes are unavailable when they cannot be read, and keeps the link", async () => {
    for (const loadPrices of [undefined, () => Promise.resolve({ failure: "network" } as const)]) {
      const reply = await replyToPriceQuery(data, "BP01-002", {
        siteUrl: SITE,
        ...(loadPrices ? { loadPrices } : {}),
      })
      expect(texts(reply).join("\n")).toContain("暫時無法讀取報價，請稍後再試。")
      expect(reply.outside?.[0]?.components[0]).toEqual(trend)
      expect(rowsInside(reply)).toEqual([])
      // No quotes were read, so no time is given for them.
      expect(texts(reply).join("\n")).not.toContain("<t:")
    }
  })

  describe("the image size and hiding the controls", () => {
    const shown = (offers: readonly Quote[] = few) => ({
      siteUrl: SITE,
      hasImage: () => true,
      loadPrices: () => Promise.resolve(loaded(offers)),
    })
    const first = (offers?: readonly Quote[]) => replyToPriceQuery(data, "BP01-002", shown(offers))
    const under = (reply: PriceReply) => reply.outside?.[0]?.components ?? []
    const labels = (reply: PriceReply) =>
      under(reply).map((item) => (item.type === 2 ? item.label : ""))
    /** The preview after the button with that label is pressed. */
    const press = async (reply: PriceReply, label: string, offers?: readonly Quote[]) => {
      const button = [...under(reply), ...rowsInside(reply).flatMap((row) => row.components)].find(
        (item): item is Button => item.type === 2 && item.label === label,
      )
      const pressed = await replyToPriceControl(
        data,
        button?.custom_id ?? "",
        undefined,
        shown(offers),
      )
      if (!pressed) throw new Error(`no button "${label}" redrew the preview`)
      return pressed
    }
    const selectId = (reply: PriceReply) => {
      const select = reply.components[0]?.components[0]
      return select?.type === 3 ? select.custom_id : ""
    }

    it("offers both under the container after the link and the card, in a card reply's order and words", async () => {
      const reply = await first()
      expect(under(reply)).toEqual([
        trend,
        {
          type: 2,
          style: 2,
          label: "查看卡片",
          custom_id: expect.stringMatching(/^price:p:v3:card:l:/u),
        },
        {
          type: 2,
          style: 2,
          label: "小圖",
          custom_id: expect.stringMatching(/^price:p:v3:image:s:/u),
        },
        {
          type: 2,
          style: 2,
          label: "隱藏操作列",
          custom_id: expect.stringMatching(/^price:p:v3:close:l:/u),
        },
      ])
      // Large to begin with: the image across the box, between the name and the overview.
      expect(reply.container.components.slice(0, 3).map((part) => part.type)).toEqual([10, 12, 10])
      // A card without an image has no size to change.
      expect(labels(await draw())).toEqual(["在 svekit 看走勢", "查看卡片", "隱藏操作列"])
    })

    it("draws the image small beside the name, and changes nothing else", async () => {
      const large = await press(await first(), "改依店家排列")
      const small = await press(large, "小圖")
      const [heading, gallery, overview] = large.container.components
      expect(heading).toEqual({ type: 10, content: "## 試作隊長\n-# 試作の隊長" })
      if (heading?.type !== 10 || overview?.type !== 10)
        throw new Error("missing price preview text")
      const image = gallery?.type === 12 ? gallery.items[0] : undefined
      if (!image) throw new Error("missing price preview image")
      expect(small.container.components[0]).toEqual({
        type: 9,
        components: [heading, overview],
        accessory: { type: 11, ...image },
      })
      expect(small.container.components.some((part) => part.type === 12)).toBe(false)
      expect(small.container.components.slice(1).map((part) => part.type)).toEqual(
        large.container.components.slice(3).map((part) => part.type),
      )
      expect(small.image).toEqual(large.image)
      // The quotes stay shop by shop, and every control keeps both choices.
      expect(listed(small)).toEqual(listed(large))
      expect(sortButton(small)).toMatchObject({
        label: "改依價格排列",
        custom_id: expect.stringMatching(/^price:p:v3:show:s:/u),
      })
      expect(selectId(small)).toMatch(/^price:s:v3:print:s:/u)
      expect(labels(small)).toEqual(["在 svekit 看走勢", "查看卡片", "大圖", "隱藏操作列"])
      expect(under(small).map((item) => item.custom_id)).toEqual([
        undefined,
        expect.stringMatching(/^price:s:v3:card:s:/u),
        expect.stringMatching(/^price:s:v3:image:l:/u),
        expect.stringMatching(/^price:s:v3:close:s:/u),
      ])
      // And back.
      const again = await press(small, "大圖")
      expect(again).toEqual(large)
      // Another order keeps the small image.
      expect((await press(small, "改依價格排列")).container.components[0]?.type).toBe(9)
    })

    it("does not redraw the preview when the card button is used", async () => {
      const preview = await first()
      const cardId =
        under(preview).find((item) => item.type === 2 && item.label === "查看卡片")?.custom_id ?? ""
      const loadPrices = mock(shown().loadPrices)
      await expect(replyToPriceControl(data, cardId, undefined, { loadPrices })).resolves.toBeNull()
      expect(loadPrices).not.toHaveBeenCalled()
    })

    it("takes the controls away for good, leaving what is shown", async () => {
      const small = await press(await press(await first(), "改依店家排列"), "小圖")
      const bare = await press(small, "隱藏操作列")
      expect(bare.components).toEqual([])
      expect(bare.outside).toBeUndefined()
      expect(rowsInside(bare)).toEqual([])
      expect(replyLayout(bare).map((item) => item.type)).toEqual([17])
      // The same image, the same quotes in the same order.
      expect(bare.container.components[0]).toEqual(small.container.components[0])
      expect(bare.image).toEqual(small.image)
      expect(listed(bare)).toEqual(listed(small))
      expect(texts(bare)).toEqual(texts(small))
    })

    it("stays within 40 components and 4,000 characters with the small image and every button", async () => {
      for (let shops = 2; shops <= 24; shops++) {
        const offers = SHOPS.slice(0, shops).map((id, index) => offer(index + 1, id, 1000 + index))
        const reply = await press(
          await press(await first(offers), "改依店家排列", offers),
          "小圖",
          offers,
        )
        expect(labels(reply)).toHaveLength(4)
        expect(count(replyLayout(reply))).toBeLessThanOrEqual(40)
        expect(quotes(reply)).toBe(shops)
      }
      const many = Array.from({ length: 150 }, (_, index) => offer(index + 1, "a", 1000 + index))
      const full = await press(await first(many), "小圖", many)
      const section = full.container.components[0]
      const written = [
        ...(section?.type === 9 ? section.components.map((part) => part.content) : []),
        ...texts(full),
      ]
      expect(written.reduce((sum, text) => sum + text.length, 0)).toBeLessThanOrEqual(4000)
      expect(texts(full)).toContain(MORE)
    })

    it("counts the escaped printed name when the quotes fill the message", async () => {
      const view = await readCardView(data, { intId: 1002, lang: "zh-Hant", face: 0 })
      if (!view) throw new Error("the synthetic printing has no card view")
      const decoration = "*".repeat(100)
      const escaped = "\\*".repeat(100)
      const offers = Array.from({ length: 80 }, (_, index) => offer(index + 1, "a", 1000 + index))
      const reply = priceReply(
        { ...view, originalName: `${decoration}試作の隊長${decoration}` },
        { lang: "zh-Hant", image: true, imageSize: "small", prices: loaded(offers) },
      )
      const [section] = reply.container.components
      if (section?.type !== 9) throw new Error("the preview has no thumbnail section")
      expect(section.components[0]?.content).toBe(`## 試作隊長\n-# ${escaped}試作の隊長${escaped}`)
      const written = [...section.components.map((part) => part.content), ...texts(reply)]
      expect(written).toContain(MORE)
      expect(written.reduce((sum, text) => sum + text.length, 0)).toBeLessThanOrEqual(4000)
    })

    it("reads its own controls: the menu alone takes a choice", () => {
      const state = { intId: 1002, lang: "zh-Hant", face: 0 } as const
      const image = priceControlId("image", state, undefined, "shop", "small")
      expect(readPriceControl(image)).toMatchObject({
        sort: "shop",
        state: { action: "image", imageSize: "small", intId: 1002 },
      })
      expect(readPriceControl(priceControlId("close", state))).toMatchObject({
        sort: "price",
        state: { action: "close", imageSize: "large" },
      })
      // The card button carries the printing and face shown, which is what it opens.
      const card = priceControlId("card", { ...state, face: 1 }, "123456789012345678", "shop")
      expect(card).toBe("price:s:v3:card:l:1002:zh:1:1002:zh:1:123456789012345678")
      expect(readPriceControl(card)).toMatchObject({
        sort: "shop",
        state: {
          action: "card",
          intId: 1002,
          lang: "zh-Hant",
          face: 1,
          userId: "123456789012345678",
        },
      })
      expect(readPriceControl(card, "1002")).toBeNull()
      const longestCard = priceControlId(
        "card",
        { intId: Number.MAX_SAFE_INTEGER, lang: "zh-Hant", face: 9 },
        "12345678901234567890",
        "shop",
      )
      expect(longestCard.length).toBeLessThanOrEqual(100)
      expect(readPriceControl(image, "1002")).toBeNull()
      expect(readPriceControl(priceControlId("print", state))).toBeNull()
      // A card reply's control is not a preview's.
      expect(readPriceControl(image.replace(":image:", ":lang:"))).toBeNull()
    })
  })

  it("says a printing has no quotes, when the prices list none for it or nothing of its set", async () => {
    const none = {
      ...loaded(few),
      book: { ...loaded(few).book, printings: {} },
    }
    for (const prices of [loaded(few), none]) {
      const options = {
        siteUrl: SITE,
        loadPrices: () => Promise.resolve(prices),
      }
      const reply = await replyToPriceQuery(data, "BP01-002", options)
      const select = reply.components[0]?.components[0]
      if (select?.type !== 3) throw new Error("the preview has no menu of printings")
      // BP01-002a: the quotes read are of BP01-002 alone, or of no printing at all.
      const chosen = await replyToPriceControl(data, select.custom_id, "1102", options)
      if (!chosen) throw new Error("the menu did not redraw the preview")
      expect(texts(chosen).join("\n")).toContain("這個版次目前沒有報價。")
      expect(quotes(chosen)).toBe(0)
      // The menu and the link stay, and the message is one Discord takes.
      expect(chosen.components[0]?.components[0]?.type).toBe(3)
      expect(chosen.outside?.[0]?.components[0]).toMatchObject({ style: 5 })
      expect(refusalsOf({ components: replyLayout(chosen) })).toEqual([])
    }
  })

  it("names a printing without a card number in the site's words in its menu and heading", async () => {
    const bare = withoutNumber(data, 1102)
    const options = {
      siteUrl: SITE,
      loadPrices: () => Promise.resolve(loaded(few)),
    }
    const reply = await replyToPriceQuery(bare, "BP01-002", options)
    const select = reply.components[0]?.components[0]
    if (select?.type !== 3) throw new Error("the preview has no menu of printings")
    expect(select.options.every((option) => option.label !== "")).toBe(true)
    expect(select.options[1]?.label.startsWith("無卡號")).toBe(true)
    const chosen = await replyToPriceControl(bare, select.custom_id, "1102", options)
    if (!chosen) throw new Error("the menu did not redraw the preview")
    expect(texts(chosen).join("\n")).toContain("無卡號")
    expect(refusalsOf({ components: replyLayout(chosen) })).toEqual([])
  })

  it("keeps the order of the quotes when another printing is chosen", async () => {
    const reply = await draw({ sort: "shop" })
    const select = reply.components[0]?.components[0]
    if (select?.type !== 3) throw new Error("the preview has no menu of printings")
    const other = select.options.find((option) => !option.default)
    const chosen = await replyToPriceControl(data, select.custom_id, other?.value, {
      loadPrices: () => Promise.resolve(loaded(few)),
    })
    const menu = chosen?.components[0]?.components[0]
    expect(menu?.type === 3 ? menu.custom_id : "").toMatch(
      new RegExp(`^price:s:v3:print:l:${other?.value ?? ""}:`, "u"),
    )
  })

  it("reads a control of its own and nothing an earlier version wrote", async () => {
    const reply = await draw()
    const select = reply.components[0]?.components[0]
    const id = select?.type === 3 ? select.custom_id : ""
    expect(id).toMatch(/^price:p:v3:print:/u)
    const other = select?.type === 3 ? select.options.find((option) => !option.default) : undefined
    expect(readPriceControl(id, other?.value)).toMatchObject({
      sort: "price",
      state: { intId: Number(other?.value) },
    })
    expect(readPriceControl(id.replace("price:p:", "price:s:"), other?.value)?.sort).toBe("shop")
    // Anything else in front of the card control is not an id this version wrote.
    const card = id.slice("price:p:".length)
    for (const old of [
      `price:live:l:${card}`,
      `price:i:${card}`,
      `price:a:${card}`,
      `price:${card}`,
    ])
      expect(readPriceControl(old, other?.value)).toBeNull()
  })
})
