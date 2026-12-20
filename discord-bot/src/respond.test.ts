import { createHash } from "node:crypto"
import { existsSync } from "node:fs"
import { mkdtemp, readdir, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { fileURLToPath } from "node:url"

import { afterAll, beforeAll, describe, expect, it } from "bun:test"

import type { Fetcher } from "../../web/src/data/cdn"
import { directoryFetcher, diskCachedFetcher } from "./data/fetcher"
import { type CardData, loadCardData } from "./data/load"
import { replyToPriceControl, replyToPriceQuery } from "./price/respond"
import { decodeCustomId, decodeListId, selectedState } from "./reply/custom-id"
import { type Button, componentsOf, type Reply, type StringSelect } from "./reply/message"
import {
  repliesToMessage,
  replyToCommand,
  replyToListControl,
  replyToQuery,
  replyToState,
  suggestCards,
} from "./respond"
import { buildRecords } from "./search/records"
import { spelledAlike, withoutNumber } from "./test-utils/cards"
import {
  boxOf,
  buttonsOf,
  effectOf,
  footerOf,
  noteOf,
  refusalsOf,
  rowsOf,
  selectsOf,
  shapeOf,
  textsOf,
  titleOf,
  topOf,
} from "./test-utils/layout"

// web's committed synthetic snapshot (`web/fixtures/snapshot`), read the way the bot reads a local
// export root. Card names here are made up; the real-name query examples live in lookup.test.ts.
const ROOT = fileURLToPath(new URL("../../web/fixtures/snapshot", import.meta.url))
const BASE = "https://export.invalid/root"
const SITE = "https://site.invalid"

let cache: string
let data: CardData
const requests: string[] = []
const counted: Fetcher = (url, init) => {
  requests.push(url)
  return directoryFetcher(BASE, ROOT)(url, init)
}
const load = () => loadCardData(BASE, { fetch: diskCachedFetcher(counted, cache), entry: "index" })

beforeAll(async () => {
  cache = await mkdtemp(path.join(tmpdir(), "svekit-bot-"))
  data = await load()
})
afterAll(async () => {
  await rm(cache, { recursive: true, force: true })
})

const rows = rowsOf
const buttons = buttonsOf
const button = (reply: Reply, label: string): Button => {
  const found = buttons(reply).find((item) => item.label.includes(label))
  if (!found) throw new Error(`no button labelled ${label}`)
  return found
}
/** The buttons of a list that pick a card: not its link, not its languages. */
const candidates = (reply: Reply) =>
  buttons(reply).filter((item) => item.url === undefined && !item.custom_id?.startsWith("v3:list:"))
/** The language buttons of a list, which are its last row when it has them. */
const languagesOf = (reply: Reply) =>
  buttons(reply).filter((item) => item.custom_id?.startsWith("v3:list:"))
const select = (reply: Reply): StringSelect | undefined => selectsOf(reply)[0]
const press = (control: Button) => {
  const state = decodeCustomId(control.custom_id ?? "")
  if (!state) throw new Error("button carries no state")
  return replyToState(data, state, {
    siteUrl: SITE,
    origin: state.origin,
    ...(state.imageSize !== undefined ? { imageSize: state.imageSize } : {}),
  })
}
const footer = footerOf
const title = titleOf

describe("loading a local export root", () => {
  it("merges both regions by card id", () => {
    expect(data.dataVersion).toBe("20260929T000000Z-0001")
    // 24 cards in the JP catalog plus one that only the EN catalog has.
    expect(data.records.list).toHaveLength(25)
    expect(Object.keys(data.records.byId.get("c:bp01-030")?.entries ?? {})).toEqual(["jp", "en"])
    expect(data.printingByIntId.get(1030)).toEqual({
      region: "jp",
      printingId: "p:bp01-030",
      cardId: "c:bp01-030",
    })
    expect(data.printingByIntId.get(5030)?.region).toBe("en")
  })

  it("rejects catalogs that saw different manifests during the same startup", async () => {
    const fetch = directoryFetcher(BASE, ROOT)
    const current = data.regions.jp.snapshot.manifestHash.replace(/^sha256:/u, "")
    const manifest = (hash: string) => `${BASE}/snapshots/manifests/${hash}.json`
    const changed = `${await (await fetch(manifest(current))).text()}\n`
    const other = createHash("sha256").update(changed).digest("hex")
    let seenIndex = false
    const rotated: Fetcher = async (url, init) => {
      if (url === manifest(other)) return new Response(changed)
      const response = await fetch(url, init)
      if (!url.endsWith("/versions/index.json")) return response
      if (seenIndex) return new Response((await response.text()).replaceAll(current, other))
      seenIndex = true
      return response
    }
    await expect(loadCardData(BASE, { fetch: rotated, entry: "index" })).rejects.toThrow(
      "different snapshot manifests",
    )
  })

  it("reads content-addressed files from disk on restart without a worker script", async () => {
    expect((await readdir(cache)).length).toBeGreaterThan(10)
    requests.length = 0
    const OriginalWorker = globalThis.Worker
    // Bun exposes Worker even when the single-file gateway cannot load its script.
    globalThis.Worker = new Proxy(OriginalWorker, {
      construct() {
        throw new Error("worker script is missing from the bundle")
      },
    })
    let again: CardData
    try {
      again = await load()
    } finally {
      globalThis.Worker = OriginalWorker
    }
    expect(again.records.list).toHaveLength(25)
    expect(requests.every((url) => url.endsWith("/snapshots/versions/index.json"))).toBe(true)
    expect(requests.length).toBeGreaterThan(0)
  })
})

describe("replies", () => {
  it("returns to the original alternate printing after switching only the language", async () => {
    const alternate = await replyToQuery(data, "BP01-002a")
    const english = await press(button(alternate, "English"))
    expect(buttons(english).some((control) => control.label.includes("↺"))).toBe(false)
    expect(footer(await press(button(english, "日本語")))).toContain("BP01-002a")
  })

  it("keeps the search link usable for a query with many equivalent separators", async () => {
    const reply = await replyToQuery(data, `試${"　".repeat(60)}作`, { siteUrl: SITE })
    const link = buttons(reply).find((item) => item.style === 5)
    expect(link?.url).toBe(`${SITE}/cards?q=${encodeURIComponent("試作")}`)
    expect(refusalsOf(reply)).toEqual([])
  })

  it("answers a name with the card: text, footer, link, image and language buttons", async () => {
    const reply = await replyToQuery(data, "試作の竜騎士", {
      siteUrl: SITE,
      hasImage: (file) => existsSync(path.join(ROOT, file)),
    })
    expect(noteOf(reply)).toBeUndefined()
    expect(reply.allowed_mentions).toEqual({ parse: [] })
    // One box with the site's dragon colour on its side bar, the card drawn large under the name.
    // Under it the row with the site link.
    expect(topOf(reply)).toEqual([17, 1])
    expect(boxOf(reply)?.accent_color).toBe(0xe38b3d)
    expect(shapeOf(reply).slice(0, 4)).toEqual([10, 12, 10, 14])
    expect(textsOf(reply).slice(0, 2)).toEqual([
      "## 試作の竜騎士",
      "**ドラゴン · フォロワー**\nコスト 6 · 5/5",
    ])
    expect(effectOf(reply)[0]?.split("\n")[0]).toBe("【進化】：EP1")
    expect(footer(reply)).toBe("BP01-030 · ゴールド · 日本語版 · データ 20260929T000000Z-0001")
    expect(reply.image).toEqual({ name: "1030.webp", path: "images/card_l/1030.webp" })
    expect(buttons(reply).slice(0, 3)).toEqual([
      {
        type: 2,
        style: 1,
        label: "日本語",
        emoji: { name: "🇯🇵" },
        custom_id: "v3:lang:l:1030:ja:0:1030:ja:0",
        disabled: true,
      },
      {
        type: 2,
        style: 2,
        label: "English",
        emoji: { name: "🇺🇸" },
        custom_id: "v3:lang:l:5030:en:0:1030:ja:0",
      },
      {
        type: 2,
        style: 2,
        label: "繁中",
        emoji: { name: "🇹🇼" },
        custom_id: "v3:lang:l:1030:zh:0:1030:ja:0",
      },
    ])
    expect(button(reply, "svekit")).toMatchObject({ style: 5, url: `${SITE}/cards/BP01-030` })
  })

  it("draws cost, attack, defense and text markers as emojis and the class before the name when they are uploaded", async () => {
    const emoji = new Map(
      ["class_dragon", "cost_6", "power", "hp"].map((base) => [base, `<:sve_${base}_0a1b2c3d:9>`]),
    )
    const reply = await replyToQuery(data, "BP01-030", { emoji })
    expect(textsOf(reply)[0]?.split("\n")).toEqual([
      "## <:sve_class_dragon_0a1b2c3d:9> 試作の竜騎士",
      "**ドラゴン · フォロワー**",
      "<:sve_cost_6_0a1b2c3d:9>\u2003<:sve_power_0a1b2c3d:9> 5\u2003<:sve_hp_0a1b2c3d:9> 5",
    ])
    // A missing emoji falls back to text on its own: here only the cost crystal is uploaded.
    const partial = await replyToQuery(data, "BP01-030", { emoji: new Map([["cost_6", "<:c:1>"]]) })
    expect(textsOf(partial)[0]?.split("\n")[0]).toBe("## 試作の竜騎士")
    expect(textsOf(partial)[0]).toContain("<:c:1> · 5/5")
  })

  it("leaves out the image and the links it was not given", async () => {
    const reply = await replyToQuery(data, "試作の竜騎士")
    expect(reply.image).toBeUndefined()
    expect(shapeOf(reply)).not.toContain(12)
    expect(buttons(reply).some((item) => item.style === 5)).toBe(false)
  })

  it("switches language through the buttons: EN is the EN printing, zh-Hant the JP one translated", async () => {
    const japanese = await replyToQuery(data, "試作の竜騎士", { siteUrl: SITE })
    const english = await press(button(japanese, "English"))
    expect(title(english)).toBe("Prototype Dragoon")
    expect(button(english, "svekit").url).toBe(`${SITE}/cards/BP01EN-030?ed=en`)
    expect(footer(english)).toContain("BP01EN-030 · Gold · EN")
    expect(button(english, "English")).toMatchObject({ style: 1, disabled: true })
    const chinese = await press(button(english, "繁中"))
    expect(title(chinese)).toBe("試作龍騎士")
    // The translated name leads and the printed one follows in small print.
    expect(textsOf(chinese)[0]?.split("\n")[1]).toBe("-# 試作の竜騎士")
    expect(footer(chinese)).toContain("BP01-030 · 金 · 日版")
    const back = await press(button(chinese, "日本語"))
    expect(title(back)).toBe("試作の竜騎士")
  })

  it("opens a card in the language its name was typed in", async () => {
    for (const [query, print, language] of [
      ["試作の竜騎士", "BP01-030 · ゴールド · 日本語版", "日本語"],
      ["試作龍騎士", "BP01-030 · 金 · 日版", "繁中"],
      ["Prototype Dragoon", "BP01EN-030 · Gold · EN", "English"],
    ] as const) {
      const reply = await replyToQuery(data, query)
      expect(title(reply)).toBe(query)
      expect(footer(reply)).toContain(print)
      // That language is where the reply starts: its button is the one switched off.
      expect(button(reply, language)).toMatchObject({ style: 1, disabled: true })
      expect(buttons(reply).filter((item) => item.disabled === true)).toHaveLength(1)
    }
    expect(title(await replyToQuery(data, "Prototype Squire"))).toBe("Prototype Squire")
  })

  it("opens a card number as the printing it names, whatever the language of whoever asks", async () => {
    for (const defaultLang of ["ja", "zh-Hant", "en"] as const) {
      for (const query of ["BP01-030", "bp01 030"]) {
        const reply = await replyToQuery(data, query, { defaultLang })
        expect(title(reply)).toBe("試作の竜騎士")
        expect(footer(reply)).toContain("BP01-030 · ゴールド · 日本語版")
      }
      const english = await replyToQuery(data, "BP01EN-030", { defaultLang })
      expect(title(english)).toBe("Prototype Dragoon")
      expect(footer(english)).toContain("BP01EN-030 · Gold · EN")
    }
  })

  it("opens a name spelled the same on both printings as its reader reads cards", async () => {
    // Prototype Dragoon as the card's Japanese name too, or its Chinese one, as some real names are.
    for (const shared of ["ja", "zh-Hant"] as const) {
      const alike = spelledAlike(data, "c:bp01-030", shared)
      for (const [defaultLang, name, print] of [
        ["en", "Prototype Dragoon", "BP01EN-030 · Gold · EN"],
        ["ja", "試作の竜騎士", "BP01-030 · ゴールド · 日本語版"],
        ["zh-Hant", "試作龍騎士", "BP01-030 · 金 · 日版"],
      ] as const) {
        const reply = await replyToQuery(alike, "Prototype Dragoon", { defaultLang })
        expect(title(reply)).toBe(name)
        expect(footer(reply)).toContain(print)
        // Autocomplete names the printing it opens, and that is the one the text typed opens.
        const [suggestion] = suggestCards(alike, "Prototype Dragoon", { defaultLang })
        expect(suggestion?.name).toBe(`${name} · ${print.split(" · ")[0] ?? ""}`)
        const picked = await replyToCommand(alike, suggestion?.value ?? "", { defaultLang })
        expect(title(picked)).toBe(name)
        expect(footer(picked)).toContain(print)
      }
    }
  })

  it("reads a list that starts with such a name as its reader does, the same cards in order", async () => {
    const alike = spelledAlike(data, "c:bp01-030", "zh-Hant")
    const listed = async (defaultLang: "ja" | "zh-Hant" | "en") =>
      candidates(await replyToQuery(alike, "Drag", { defaultLang })).map((item) => item.label)
    expect(await listed("en")).toEqual([
      "Prototype Dragoon · BP01EN-030",
      "Prototype Elder Dragon · BP01EN-031",
    ])
    expect(await listed("ja")).toEqual(["試作の竜騎士 · BP01-030", "試作の古龍 · BP01-031"])
    expect(await listed("zh-Hant")).toEqual(["試作龍騎士 · BP01-030", "試作古龍 · BP01-031"])
  })

  it("links to the first card's chosen region when its English name is listed first", async () => {
    const list = data.records.list.filter((record) => record.entries.en)
    const alike = spelledAlike(
      { ...data, records: { ...data.records, list } },
      "c:bp01-001",
      "zh-Hant",
      "en",
    )
    const reply = await replyToQuery(alike, "Prototype", { defaultLang: "ja", siteUrl: SITE })
    expect(candidates(reply)[0]?.label).toBe("試作の見習い兵 · BP01-001")
    expect(buttons(reply).find((item) => item.url)?.url).toBe(`${SITE}/cards?q=Prototype`)
  })

  it("keeps the reader's printing when the JP printing has a matching alias but no translated title", async () => {
    const alike = spelledAlike(data, "c:bp01-030", "zh-Hant")
    const jp = alike.regions.jp
    const catalog = {
      ...jp.catalog,
      summary(id: string) {
        const summary = jp.catalog.summary(id)
        return summary?.intId === 1030
          ? {
              ...summary,
              cardNo: "",
              printedCode: null,
              name: { ...summary.name, translations: {} },
            }
          : summary
      },
    }
    const untranslated = { ...alike, regions: { ...alike.regions, jp: { ...jp, catalog } } }
    const english = await replyToQuery(untranslated, "Drag", { defaultLang: "en" })
    expect(candidates(english).map((item) => item.label)).toEqual([
      "Prototype Dragoon · BP01EN-030",
      "Prototype Elder Dragon · BP01EN-031",
    ])
    const [suggestion] = suggestCards(untranslated, "Prototype Dragoon", { defaultLang: "zh-Hant" })
    expect(suggestion?.name).toBe("試作の竜騎士 · 番号なし")
    const picked = await replyToCommand(untranslated, suggestion?.value ?? "")
    expect(footer(picked)).toContain("番号なし · ゴールド · 日本語版")
    const prices = await replyToPriceQuery(untranslated, "Drag", { defaultLang: "zh-Hant" })
    const candidate = prices.container.components.find((item) => item.type === 1)?.components[0]
    if (candidate?.type !== 2 || !candidate.custom_id) throw new Error("missing price button")
    expect(candidate.label).toBe("試作の竜騎士 · 番号なし")
    const preview = await replyToPriceControl(untranslated, candidate.custom_id, undefined)
    expect(preview?.container.components[0]).toMatchObject({ type: 10, content: "## 試作の竜騎士" })
  })

  it("opens a name typed whole as the same card picked from a list in that language", async () => {
    for (const [whole, part] of [
      ["試作の竜騎士", "竜"],
      ["試作龍騎士", "龍"],
      ["Prototype Dragoon", "Drag"],
    ] as const) {
      const picked = candidates(await replyToQuery(data, part)).find((item) =>
        item.label.startsWith(whole),
      )
      if (!picked) throw new Error(`missing candidate for ${whole}`)
      expect(await replyToQuery(data, whole, { siteUrl: SITE })).toEqual(await press(picked))
    }
  })

  it("keeps a mixed list's printings until the reader presses a language button", async () => {
    const lancer = data.records.byId.get("c:sd01-002")
    const squire = data.records.byId.get("c:bp01en-090")?.entries.en
    const sharedName = squire?.names.find((name) => name.lang === "en")
    if (!lancer?.entries.jp || !lancer.entries.en || !squire || !sharedName)
      throw new Error("missing bilingual list fixtures")
    const records = buildRecords([
      {
        region: "jp",
        sets: data.records.sets.jp,
        isEvolved: () => false,
        entries: [lancer.entries.jp],
      },
      {
        region: "en",
        sets: data.records.sets.en,
        isEvolved: () => false,
        entries: [{ ...squire, aliases: [{ ...sharedName, lang: "zh-Hant" }] }, lancer.entries.en],
      },
    ])
    const pair = { ...data, records }
    const list = await replyToQuery(pair, "Prototype", { defaultLang: "zh-Hant" })
    expect(candidates(list).map((item) => item.label)).toEqual([
      "Prototype Squire · BP01EN-090",
      "Prototype Lancer · SD01EN-002",
    ])
    const chinese = decodeListId(button(list, "繁中").custom_id ?? "")
    if (!chinese) throw new Error("missing list language control")
    const switched = await replyToListControl(pair, chinese)
    expect(candidates(switched).map((item) => item.label)).toEqual([
      "Prototype Squire · BP01EN-090",
      "試作槍兵 · SD01-002",
    ])
  })

  it("offers only the languages a card has, and no row for one alone", async () => {
    const languages = (reply: Reply) =>
      buttons(reply)
        .filter((item) => item.custom_id?.startsWith("v3:lang:"))
        .map((item) => [item.label, item.style, item.disabled])
    // A card only the EN catalog has, and it has no translation: nothing to switch to.
    const english = await replyToQuery(data, "Prototype Squire")
    expect(footer(english)).toContain(" · EN")
    expect(languages(english)).toEqual([])
    expect(rowsOf(english)).toEqual([])
    // The box then ends with the small print, not with a rule over nothing.
    expect(boxOf(english)?.components.at(-1)?.type).toBe(10)
    expect(languages(await replyToQuery(data, "BP01-030"))).toEqual([
      ["日本語", 1, true],
      ["English", 2, undefined],
      ["繁中", 2, undefined],
    ])
  })

  it("resets to what the reply first showed, from another printing or face", async () => {
    const first = await replyToQuery(data, "BP01-030", { siteUrl: SITE })
    const hasReset = (reply: Reply) => buttons(reply).some((item) => item.label.startsWith("↺"))
    // Nothing to go back to yet, nor after reading it in the other languages: the button of
    // the language it started in leads back.
    expect(hasReset(first)).toBe(false)
    const english = await press(button(first, "English"))
    expect(hasReset(english)).toBe(false)
    expect(hasReset(await press(button(english, "繁中")))).toBe(false)
    expect((await press(button(english, "日本語"))).components).toEqual(first.components)
    const turned = await press(button(english, "Other face"))
    const reset = button(turned, "Reset")
    expect(reset).toMatchObject({ label: "↺ Reset", custom_id: "v3:reset:l:1030:ja:0:1030:ja:0" })
    const back = await press(reset)
    expect(back.components).toEqual(first.components)

    const printing = await replyToQuery(data, "BP01-002")
    const chosen = selectedState(select(printing)?.custom_id ?? "", "1102")
    if (!chosen) throw new Error("missing printing control")
    const other = await replyToState(data, chosen, { origin: chosen.origin })
    expect(button(other, "リセット").custom_id).toBe("v3:reset:l:1002:ja:0:1002:ja:0")
  })

  it("starts a card picked from a list or a suggestion as its own first state", async () => {
    const list = await replyToQuery(data, "試作")
    const [candidate] = buttons(list)
    if (!candidate) throw new Error("missing first candidate")
    const picked = await press(candidate)
    // Where it starts is where "reset" would lead, so there is no such button yet.
    expect(buttons(picked).some((item) => item.label.includes("リセット"))).toBe(false)
    const origins = buttons(picked).flatMap((item) => decodeCustomId(item.custom_id ?? "") ?? [])
    expect(origins.every((state) => state.origin.intId === origins[0]?.intId)).toBe(true)
  })

  it("turns a double-faced card over and back", async () => {
    const front = await replyToQuery(data, "BP01-030", { siteUrl: SITE })
    const flip = button(front, "もう一方の面")
    expect(flip.custom_id).toBe("v3:face:l:1030:ja:1:1030:ja:0")
    const back = await press(flip)
    expect(button(back, "もう一方の面").custom_id).toBe("v3:face:l:1030:ja:0:1030:ja:0")
    expect(title(back)).toBeTruthy()
  })

  it("offers the card's other printings of the region in a select", async () => {
    const reply = await replyToQuery(data, "BP01-002")
    const menu = select(reply)
    expect(menu).toEqual({
      type: 3,
      custom_id: "v3:print:l:1002:ja:0:1002:ja:0",
      placeholder: "収録",
      options: [
        { label: "BP01-002 シルバー", value: "1002", default: true },
        { label: "BP01-002a シルバー", value: "1102" },
      ],
    })
    const chosen = selectedState(menu?.custom_id ?? "", "1102")
    if (!chosen) throw new Error("missing printing control")
    const other = await replyToState(data, chosen)
    expect(footer(other)).toContain("BP01-002a")
    expect(select(other)?.options.map((option) => option.default)).toEqual([undefined, true])
    // A card with one printing has nothing to choose.
    expect(select(await replyToQuery(data, "BP01-030"))).toBeUndefined()
  })

  it("names a printing without a card number in the site's words, so no label is empty", async () => {
    // Discord refuses the whole message for one empty option label.
    const bare = withoutNumber(data, 1102)
    const reply = await replyToQuery(bare, "BP01-002")
    expect(select(reply)?.options.map((option) => option.label)).toEqual([
      "BP01-002 シルバー",
      "番号なし シルバー",
    ])
    expect(refusalsOf(reply)).toEqual([])
    const chosen = selectedState(select(reply)?.custom_id ?? "", "1102")
    if (!chosen) throw new Error("missing printing control")
    const other = await replyToState(bare, chosen)
    expect(footer(other).startsWith("番号なし · ")).toBe(true)
    expect(refusalsOf(other)).toEqual([])
    // Its language buttons word it in theirs.
    const zh = await replyToState(bare, { ...chosen, lang: "zh-Hant" })
    expect(select(zh)?.options[1]?.label.startsWith("無卡號")).toBe(true)
  })

  it("draws every printing of every card as a message Discord takes", async () => {
    for (const intId of data.printingByIntId.keys()) {
      const lang = data.printingByIntId.get(intId)?.region === "en" ? "en" : "ja"
      const reply = await replyToState(data, { intId, lang, face: 0 }, { siteUrl: SITE })
      expect(refusalsOf(reply), String(intId)).toEqual([])
    }
  })

  it("writes the asking user into every control", async () => {
    const reply = await replyToQuery(data, "BP01-002", { userId: "123456789012345678" })
    const ids = [...buttons(reply).map((item) => item.custom_id), select(reply)?.custom_id]
    expect(ids.every((id) => id?.endsWith(":123456789012345678"))).toBe(true)
  })

  describe("a card number that several cards share the start of", () => {
    const USER = "123456789012345678"
    const options = { siteUrl: SITE, userId: USER }
    const languages = languagesOf
    const names = (reply: Reply) => candidates(reply).map((item) => item.label.split(" · ")[0])
    const numbers = (reply: Reply) => candidates(reply).map((item) => item.label.split(" · ")[1])
    /** The list after its button for that language is pressed. */
    const read = (reply: Reply, label: string) => {
      const control = decodeListId(button(reply, label).custom_id ?? "")
      if (!control) throw new Error(`no language button ${label}`)
      return replyToListControl(data, control, options)
    }

    it("lists them in a box, named in Japanese as a card opens, with the languages to read them in", async () => {
      const reply = await replyToQuery(data, "BP01-00", options)
      expect(topOf(reply)).toEqual([17])
      // Worded in the reader's language; the names are the cards' own.
      expect(textsOf(reply)).toEqual(["「BP01-00」有 4 張符合，請選一張："])
      expect(candidates(reply)).toEqual(
        [1001, 1002, 1003, 1004].map((intId, index) => ({
          type: 2,
          style: 2,
          label: expect.stringMatching(new RegExp(`^試作の.+ · BP01-00${String(index + 1)}$`, "u")),
          custom_id: `v3:show:l:${String(intId)}:ja:0:${String(intId)}:ja:0:${USER}`,
        })),
      )
      expect(languages(reply)).toEqual([
        {
          type: 2,
          style: 1,
          label: "日本語",
          emoji: { name: "🇯🇵" },
          custom_id: `v3:list:zh:ja:${USER}:BP01-00`,
          disabled: true,
        },
        {
          type: 2,
          style: 2,
          label: "English",
          emoji: { name: "🇺🇸" },
          custom_id: `v3:list:zh:en:${USER}:BP01-00`,
        },
        {
          type: 2,
          style: 2,
          label: "繁中",
          emoji: { name: "🇹🇼" },
          custom_id: `v3:list:zh:zh:${USER}:BP01-00`,
        },
      ])
      // The reader's own language words the list, whatever it is; the names stay Japanese.
      const english = await replyToQuery(data, "BP01-00", { ...options, defaultLang: "en" })
      expect(textsOf(english)).toEqual(['4 cards match "BP01-00". Pick one:'])
      expect(names(english)).toEqual(names(reply))
    })

    it("names them in the language pressed, and opens the card picked in it", async () => {
      const japanese = await replyToQuery(data, "BP01-00", options)
      for (const [label, lang] of [
        ["繁中", "zh-Hant"],
        ["English", "en"],
      ] as const) {
        const list = await read(japanese, label)
        // The same box, the same wording and numbers; other names, another button standing out.
        expect(topOf(list)).toEqual([17])
        expect(textsOf(list)).toEqual(textsOf(japanese))
        expect(numbers(list)).toEqual(numbers(japanese))
        expect(names(list)).not.toEqual(names(japanese))
        expect(languages(list).map((item) => item.style)).toEqual(
          label === "English" ? [2, 1, 2] : [2, 2, 1],
        )
        for (const candidate of candidates(list)) {
          const state = decodeCustomId(candidate.custom_id ?? "")
          expect(state).toMatchObject({ action: "show", lang, userId: USER })
          // Picked, the card is that card in that language, and starts there.
          const card = await press(candidate)
          expect(titleOf(card)).toBe(candidate.label.split(" · ")[0])
          expect(buttons(card).some((item) => item.label.startsWith("↺"))).toBe(false)
        }
        // And back to Japanese, as it was.
        expect((await read(list, "日本語")).components).toEqual(japanese.components)
      }
      // English is the EN printing, as the English button of a card leads to it.
      const english = await read(japanese, "English")
      const [candidate] = candidates(english)
      if (!candidate) throw new Error("missing English candidate")
      expect(footer(await press(candidate))).toContain("BP01EN-001")
    })

    it("opens in English for an EN card number", async () => {
      const reply = await replyToQuery(data, "BP01EN-00", options)
      expect(topOf(reply)).toEqual([17])
      expect(languages(reply).map((item) => item.style)).toEqual([2, 1, 2])
      expect(numbers(reply).every((number) => number?.startsWith("BP01EN-00"))).toBe(true)
      for (const candidate of candidates(reply))
        expect(decodeCustomId(candidate.custom_id ?? "")).toMatchObject({ lang: "en" })
      // In Japanese they are the JP printings of the same cards, under the numbers typed.
      const japanese = await read(reply, "日本語")
      expect(numbers(japanese)).toEqual(numbers(reply))
      expect(names(japanese).every((name) => name?.startsWith("試作"))).toBe(true)
    })

    it("keeps the first row and the link for more than nine", async () => {
      const reply = await replyToQuery(data, "BP01-0", options)
      const [text] = textsOf(reply)
      expect(text).toMatch(/^「BP01-0」有 \d+ 張符合，請選一張：\n還有 \d+ 筆，請再多打幾個字$/u)
      // Two candidates, the link in a row of its own, the languages.
      expect(rowsOf(reply).map((row) => row.components.length)).toEqual([2, 1, 3])
      expect(button(reply, "在 svekit 看全部").url).toBe(`${SITE}/cards?q=BP01-0`)
      expect(componentsOf(reply).length).toBeLessThanOrEqual(40)
      const chinese = await read(reply, "繁中")
      if (text === undefined) throw new Error("missing list prompt")
      expect(textsOf(chinese)).toEqual([text])
      expect(rowsOf(chinese).map((row) => row.components.length)).toEqual([2, 1, 3])
    })
  })

  describe("a name that several cards have", () => {
    const USER = "123456789012345678"
    const options = { siteUrl: SITE, userId: USER }
    const read = (reply: Reply, label: string) => {
      const control = decodeListId(button(reply, label).custom_id ?? "")
      if (!control) throw new Error(`no language button ${label}`)
      return replyToListControl(data, control, options)
    }
    const standsOut = (reply: Reply) =>
      languagesOf(reply)
        .filter((item) => item.style === 1)
        .map((item) => item.label)

    it("lists them in the same box as a card number, named in the language typed", async () => {
      const reply = await replyToQuery(data, "竜", options)
      expect(topOf(reply)).toEqual([17])
      expect(boxOf(reply)?.components.map((item) => item.type)).toEqual([10, 1, 1, 1])
      // Worded as it was typed, whatever the reader's own language.
      expect(textsOf(reply)).toEqual(["「竜」に 3 枚が該当します。選んでください："])
      expect(rowsOf(reply).map((row) => row.components.length)).toEqual([2, 1, 3])
      expect(standsOut(reply)).toEqual(["日本語"])
      expect(languagesOf(reply).map((item) => item.custom_id)).toEqual([
        `v3:list:ja:ja:${USER}:竜`,
        `v3:list:ja:en:${USER}:竜`,
        `v3:list:ja:zh:${USER}:竜`,
      ])
      for (const [query, label] of [
        ["l", "English"],
        ["龍", "繁中"],
      ] as const)
        expect(standsOut(await replyToQuery(data, query, options))).toEqual([label])
      // Cards without an EN printing: no button that would change nothing.
      const fairies = await replyToQuery(data, "妖精", options)
      expect(languagesOf(fairies).map((item) => item.label)).toEqual(["日本語", "繁中"])
    })

    it("names them in the language pressed, and opens the card picked in it", async () => {
      const japanese = await replyToQuery(data, "竜", options)
      for (const [label, lang] of [
        ["繁中", "zh-Hant"],
        ["English", "en"],
      ] as const) {
        const list = await read(japanese, label)
        // Only the names change: the wording stays as the name was typed.
        expect(textsOf(list)).toEqual(textsOf(japanese))
        expect(standsOut(list)).toEqual([label])
        expect(candidates(list).map((item) => item.label)).not.toEqual(
          candidates(japanese).map((item) => item.label),
        )
        for (const candidate of candidates(list)) {
          expect(decodeCustomId(candidate.custom_id ?? "")).toMatchObject({ lang, userId: USER })
          expect(titleOf(await press(candidate))).toBe(candidate.label.split(" · ")[0])
        }
        expect((await read(list, "日本語")).components).toEqual(japanese.components)
      }
      // English names the EN printing, number and all, as picking it opens that printing.
      const english = await read(japanese, "English")
      expect(candidates(english).map((item) => item.label.split(" · ")[1])).toEqual([
        "BP01EN-030",
        "BP01EN-081",
        "BP01EN-082",
      ])
    })
  })

  it("lists two to nine matches as buttons that open the card", async () => {
    const reply = await replyToQuery(data, "竜", { siteUrl: SITE })
    // Two to a row, the third in a row of its own, then the languages.
    expect(topOf(reply)).toEqual([17])
    expect(rows(reply).map((row) => row.components.length)).toEqual([2, 1, 3])
    expect(textsOf(reply)).toEqual(["「竜」に 3 枚が該当します。選んでください："])
    expect(candidates(reply)).toEqual([
      {
        type: 2,
        style: 2,
        label: "試作の竜騎士 · BP01-030",
        custom_id: "v3:show:l:1030:ja:0:1030:ja:0",
      },
      {
        type: 2,
        style: 2,
        label: "試作の子竜 · BP01-081",
        custom_id: "v3:show:l:1081:ja:0:1081:ja:0",
      },
      {
        type: 2,
        style: 2,
        label: "試作の成竜 · BP01-082",
        custom_id: "v3:show:l:1082:ja:0:1082:ja:0",
      },
    ])
    expect(title(await press(button(reply, "子竜")))).toBe("試作の子竜")
  })

  it("lists all of up to nine, two to a row, without the site link or a request to type more", async () => {
    const five = await replyToQuery(data, "er", { siteUrl: SITE })
    expect(textsOf(five)).toEqual(['5 cards match "er". Pick one:'])
    expect(rows(five).map((row) => row.components.length)).toEqual([2, 2, 1, 3])
    const seven = await replyToQuery(data, "l", { siteUrl: SITE })
    expect(textsOf(seven)).toEqual(['7 cards match "l". Pick one:'])
    expect(rows(seven).map((row) => row.components.length)).toEqual([2, 2, 2, 1, 3])
    expect(buttons(seven).every((item) => item.url === undefined)).toBe(true)
    expect(new Set(candidates(seven).map((item) => item.custom_id)).size).toBe(7)
    // The list names cards as they were typed, and the card picked opens in that language.
    expect(title(await press(button(seven, "Whelp")))).toBe("Prototype Whelp")
  })

  it("lists the first row of ten or more and asks for more characters", async () => {
    const reply = await replyToQuery(data, "Prototype", { siteUrl: SITE })
    const total = data.records.list.filter((record) =>
      record.names.some((name) => name.normalized.includes("prototype")),
    ).length
    expect(total).toBeGreaterThan(9)
    const asks = `${String(total)} cards match "Prototype". Pick one:\n${String(total - 2)} more — type a few more characters`
    expect(textsOf(reply)).toEqual([asks])
    // The two candidates, the link in a row of its own, the languages.
    expect(rows(reply).map((row) => row.components.length)).toEqual([2, 1, 3])
    expect(buttons(reply)[2]).toMatchObject({
      style: 5,
      label: "View all on svekit",
      url: `${SITE}/cards?q=Prototype&ed=en`,
    })
    expect(candidates(await replyToQuery(data, "Prototype"))).toHaveLength(2)
  })

  it("says so when a partial or misspelt name is only a guess", async () => {
    const partial = await replyToQuery(data, "試作の竜")
    expect(noteOf(partial)).toBe("もしかして **試作の竜騎士**")
    expect(title(partial)).toBe("試作の竜騎士")
    const typo = await replyToQuery(data, "Prototpye Dragoon")
    expect(noteOf(typo)).toBe("Did you mean **Prototype Dragoon**?")
    expect(title(typo)).toBe("Prototype Dragoon")
    const chinese = await replyToQuery(data, "試作龍")
    expect(noteOf(chinese)).toBe("可能是 **試作龍騎士**")
    expect(title(chinese)).toBe("試作龍騎士")
  })

  it("says when nothing matches, without letting the echoed text format or ping", async () => {
    expect(await replyToQuery(data, "*@everyone*")).toEqual({
      components: [{ type: 10, content: "找不到「\\*@everyone\\*」" }],
      allowed_mentions: { parse: [] },
    })
    expect(noteOf(await replyToQuery(data, "zzzzzz", { defaultLang: "en" }))).toBe(
      'No card found for "zzzzzz"',
    )
  })

  it("answers each reference of a message, up to three, and mentions the rest", async () => {
    const replies = await repliesToMessage(
      data,
      "[[BP01-001]] と [[試作の火球]]、[[zzzzzz]]、[[BP01-003]] `[[BP01-010]]`",
    )
    expect(replies.map((reply) => title(reply) ?? noteOf(reply))).toEqual([
      "試作の見習い兵",
      "試作の火球",
      "找不到「zzzzzz」",
      "一則訊息最多查 3 張，另外 1 個沒有處理",
    ])
    expect(await repliesToMessage(data, "no card here")).toEqual([])
  })

  it("asks to search again when a control names a printing the snapshot no longer has", async () => {
    const reply = await replyToState(data, { intId: 999999, lang: "ja", face: 0 })
    expect(reply.components).toEqual([
      { type: 10, content: "カードデータが更新されました。もう一度検索してください" },
    ])
  })
})

describe("a base card and its evolved card", () => {
  // The synthetic snapshot has no same-name pair, so the pairing `buildRecords` derives from
  // names (covered in lookup.test.ts) is set here on two of its cards.
  beforeAll(() => {
    const base = data.records.byId.get("c:bp01-081")
    const evolved = data.records.byId.get("c:bp01-082")
    if (!base || !evolved) throw new Error("fixture cards missing")
    base.evolvedId = evolved.cardId
    evolved.baseId = base.cardId
  })

  it("switch back and forth through one button that carries the other card's state", async () => {
    const base = await replyToQuery(data, "BP01-081", { siteUrl: SITE })
    expect(title(base)).toBe("試作の子竜")
    const toEvolved = button(base, "進化後")
    expect(toEvolved.custom_id).toBe("v3:evolve:l:1082:ja:0:1081:ja:0")
    const evolved = await press(toEvolved)
    expect(title(evolved)).toBe("試作の成竜")
    const toBase = button(evolved, "進化前")
    expect(toBase.custom_id).toBe("v3:evolve:l:1081:ja:0:1081:ja:0")
    expect(buttons(evolved).some((item) => item.label.includes("進化後"))).toBe(false)
    expect(title(await press(toBase))).toBe("試作の子竜")
  })

  it("keep the language and the region when switching", async () => {
    const english = await replyToQuery(data, "BP01EN-081")
    expect(button(english, "Evolved").custom_id).toBe("v3:evolve:l:5082:en:0:5081:en:0")
    const evolved = await press(button(english, "Evolved"))
    expect(footer(evolved)).toContain("BP01EN-082")
    expect(button(evolved, "Base").custom_id).toBe("v3:evolve:l:5081:en:0:5081:en:0")
  })

  it("show the evolved card itself for its card number, and the base card for the shared name", async () => {
    expect(title(await replyToQuery(data, "BP01-082"))).toBe("試作の成竜")
    expect(
      buttons(await replyToQuery(data, "試作の竜騎士")).some((item) => item.label.includes("進化")),
    ).toBe(false)
  })
})
