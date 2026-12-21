import { describe, expect, it } from "bun:test"

import {
  buttonsOf,
  effectOf,
  footerOf,
  noteOf,
  outsideOf,
  rowsOf,
  selectsOf,
  shapeOf,
  textsOf,
  titleOf,
  topOf,
} from "../test-utils/layout"
import type { CardView, RelatedCard } from "./card"
import type { CardState } from "./custom-id"
import {
  type Button,
  cardReply,
  choicesReply,
  COMPONENT_LIMIT,
  componentsOf,
  plainReply,
  type StringSelect,
  TEXT_LIMIT,
} from "./message"

// What a card reply is made of once the card has been read, without any snapshot: which rows of
// controls it gets and what the footer says about the translation.

const STATE: CardState = { intId: 1030, lang: "zh-Hant", face: 0 }
const view = (over: Partial<CardView> = {}): CardView => ({
  state: STATE,
  cardId: "c:1030",
  region: "jp",
  name: "試作龍騎士",
  designClass: "dragon",
  cost: 6,
  attack: 5,
  defense: 5,
  kinds: [],
  traits: [],
  effect: ["1枚引く。"],
  related: [],
  cardNo: "BP01-030",
  faceCount: 1,
  languages: { ja: { ...STATE, lang: "ja" }, en: null, "zh-Hant": STATE },
  printings: [{ intId: 1030, cardNo: "BP01-030", current: true }],
  sitePath: "/cards/BP01-030",
  imagePath: "images/card_l/1030.webp",
  dataVersion: "20260929T000000Z-0001",
  ...over,
})
const related = (count: number): RelatedCard[] =>
  Array.from({ length: count }, (_, index) => ({
    state: { intId: 2000 + index, lang: "zh-Hant", face: 0 },
    name: `試作卡 ${String(index + 1)}`,
    cardNo: `BP01-T${String(index + 1).padStart(2, "0")}`,
    designClass: index % 2 === 0 ? "dragon" : "neutral",
  }))
const footer = (card: CardView) => footerOf(cardReply(card))
const rows = (card: CardView, origin?: CardState) =>
  rowsOf(cardReply(card, { siteUrl: "https://site.invalid", ...(origin ? { origin } : {}) }))

describe("the translation note in the footer", () => {
  it("names a machine translation, and adds the proofreading notice only for low confidence", () => {
    const base = "BP01-030 · 日版 · 資料 20260929T000000Z-0001"
    expect(footer(view())).toBe(base)
    expect(footer(view({ translation: { machine: false, lowConfidence: false } }))).toBe(base)
    expect(footer(view({ translation: { machine: true, lowConfidence: false } }))).toBe(
      `${base} · 機器譯文`,
    )
    expect(footer(view({ translation: { machine: true, lowConfidence: true } }))).toBe(
      `${base} · 機器譯文 · 待校對`,
    )
  })

  it("says it in the language shown", () => {
    const translation = { machine: true, lowConfidence: true }
    const english = footer(view({ state: { ...STATE, lang: "en" }, translation }))
    expect(english).toContain("Machine translation · Translation awaiting proofreading")
    const japanese = footer(view({ state: { ...STATE, lang: "ja" }, translation }))
    expect(japanese).toContain("機械訳 · 翻訳要校正")
  })
})

describe("the layout of a card", () => {
  const TEXT = 10
  const SECTION = 9
  const GALLERY = 12
  const RULE = 14
  const ROW = 1

  it("is one box in the class colour: name, large image, type line, text, small print, controls", () => {
    const reply = cardReply(view({ classLabel: "龍族", typeLabel: "從者" }), { image: true })
    // Under the box, the row with the button that changes the image.
    expect(topOf(reply)).toEqual([17, 1])
    expect(reply.components[0]).toMatchObject({ type: 17, accent_color: 0xe38b3d })
    expect(shapeOf(reply)).toEqual([TEXT, GALLERY, TEXT, RULE, TEXT, TEXT, RULE, ROW])
    expect(textsOf(reply)).toEqual([
      "## 試作龍騎士",
      "**龍族 · 從者**\n費用 6 · 5/5",
      "1枚引く。",
      "-# BP01-030 · 日版 · 資料 20260929T000000Z-0001",
    ])
    // The image is the uploaded file, with the card name as its alt text.
    expect(componentsOf(reply).find((item) => item.type === GALLERY)).toEqual({
      type: GALLERY,
      items: [{ media: { url: "attachment://1030.webp" }, description: "試作龍騎士" }],
    })
    expect(reply.image).toEqual({ name: "1030.webp", path: "images/card_l/1030.webp" })
  })

  it("puts a small image beside the name and the type line instead, when asked", () => {
    const card = view({ classLabel: "龍族", typeLabel: "從者" })
    const reply = cardReply(card, { image: true, imageSize: "small" })
    expect(shapeOf(reply)).toEqual([SECTION, RULE, TEXT, TEXT, RULE, ROW])
    expect(componentsOf(reply).find((item) => item.type === SECTION)).toEqual({
      type: SECTION,
      components: [
        { type: TEXT, content: "## 試作龍騎士" },
        { type: TEXT, content: "**龍族 · 從者**\n費用 6 · 5/5" },
      ],
      accessory: {
        type: 11,
        media: { url: "attachment://1030.webp" },
        description: "試作龍騎士",
      },
    })
  })

  it("is the same box without an image when there is no file to show", () => {
    for (const imageSize of ["large", "small"] as const) {
      const reply = cardReply(view(), { imageSize })
      expect(shapeOf(reply)).toEqual([TEXT, RULE, TEXT, TEXT, RULE, ROW])
      expect(reply.image).toBeUndefined()
      expect(textsOf(reply)[0]).toBe("## 試作龍騎士\n費用 6 · 5/5")
    }
  })

  it("heads the box with the class icon and the name, the printed name small under a translation", () => {
    const emoji = new Map([["class_dragon", "<:sve_class_dragon_0a1b2c3d:71>"]])
    const reply = cardReply(view({ originalName: "試作の竜騎士" }), { emoji })
    expect(textsOf(reply)[0]?.split("\n").slice(0, 2)).toEqual([
      "## <:sve_class_dragon_0a1b2c3d:71> 試作龍騎士",
      "-# 試作の竜騎士",
    ])
    expect(titleOf(reply)).toBe("試作龍騎士")
  })

  it("keeps a line said about the card above the box", () => {
    const reply = cardReply(view(), { note: "可能是 **試作龍騎士**" })
    expect(reply.components.map((item) => item.type)).toEqual([TEXT, 17])
    expect(noteOf(reply)).toBe("可能是 **試作龍騎士**")
  })

  it("ends with the small print once the controls were taken off", () => {
    const reply = cardReply(view(), { image: true, controls: false, closable: true })
    expect(shapeOf(reply)).toEqual([TEXT, GALLERY, TEXT, RULE, TEXT, TEXT])
    expect(rowsOf(reply)).toEqual([])
    expect(footerOf(reply)).toBe("BP01-030 · 日版 · 資料 20260929T000000Z-0001")
  })

  it("tells above the printing select when a card has more printings than it holds", () => {
    const printings = Array.from({ length: 30 }, (_, index) => ({
      intId: 1030 + index,
      cardNo: `BP01-${String(30 + index).padStart(3, "0")}`,
      current: index === 0,
    }))
    const reply = cardReply(view({ printings }))
    expect(shapeOf(reply).slice(-2)).toEqual([TEXT, ROW])
    expect(textsOf(reply).at(-1)).toBe("-# 版次（30） · 選單列出 25 個，其餘請到網站看")
    expect(selectsOf(reply)[0]?.options).toHaveLength(25)
    // A current printing past the first 25 takes the last place, so it can still be shown.
    const late = printings.map((printing, index) => ({ ...printing, current: index === 28 }))
    const options = selectsOf(cardReply(view({ printings: late })))[0]?.options ?? []
    expect(options).toHaveLength(25)
    expect(options.at(-1)).toEqual({ label: "BP01-058", value: "1058", default: true })
    // Without the select there is nothing to tell.
    expect(textsOf(cardReply(view({ printings }), { controls: false })).at(-1)).toContain("資料")
  })
})

describe("the button that opens the quotes", () => {
  const site = { siteUrl: "https://site.invalid" }
  const labels = (reply: ReturnType<typeof cardReply>) =>
    outsideOf(reply)?.components.map((item) => (item as Button).label)

  it("sits under the box after the site link, for the printing and face shown", () => {
    const origin: CardState = { intId: 1002, lang: "ja", face: 0 }
    const reply = cardReply(view({ state: { ...STATE, face: 1 }, faceCount: 2 }), {
      ...site,
      image: true,
      closable: true,
      offersPrices: true,
      imageSize: "small",
      origin,
      userId: "123456789012345678",
    })
    expect(labels(reply)).toEqual(["在 svekit 開啟", "查看價格", "大圖", "隱藏操作列"])
    expect(outsideOf(reply)?.components[1]).toEqual({
      type: 2,
      style: 2,
      label: "查看價格",
      custom_id: "v3:price:s:1030:zh:1:1002:ja:0:123456789012345678",
    })
  })

  it("says it in the language shown", () => {
    const shown = (lang: CardState["lang"]) =>
      labels(cardReply(view({ state: { ...STATE, lang } }), { offersPrices: true }))
    expect([shown("ja"), shown("en")]).toEqual([["価格を見る"], ["View prices"]])
  })

  it("comes only when asked for, and goes with the controls", () => {
    expect(labels(cardReply(view(), { ...site, closable: true }))).toEqual([
      "在 svekit 開啟",
      "隱藏操作列",
    ])
    expect(topOf(cardReply(view(), { offersPrices: true, controls: false }))).toEqual([17])
  })
})

describe("the button that draws the image the other way", () => {
  const site = { siteUrl: "https://site.invalid" }
  const labels = (reply: ReturnType<typeof cardReply>) =>
    outsideOf(reply)?.components.map((item) => (item as Button).label)
  const ids = (reply: ReturnType<typeof cardReply>) =>
    buttonsOf(reply).flatMap((item) => item.custom_id ?? [])

  it("sits under the box between the site link and the hide button, named for what it gives", () => {
    const large = cardReply(view(), { ...site, image: true, closable: true })
    expect(labels(large)).toEqual(["在 svekit 開啟", "小圖", "隱藏操作列"])
    expect(outsideOf(large)?.components[1]).toEqual({
      type: 2,
      style: 2,
      label: "小圖",
      custom_id: "v3:image:s:1030:zh:0:1030:zh:0",
    })
    const small = cardReply(view(), { ...site, image: true, closable: true, imageSize: "small" })
    expect(labels(small)).toEqual(["在 svekit 開啟", "大圖", "隱藏操作列"])
    expect((outsideOf(small)?.components[1] as Button).custom_id).toBe(
      "v3:image:l:1030:zh:0:1030:zh:0",
    )
    // A private copy has it too, without the hide button.
    expect(labels(cardReply(view(), { ...site, image: true }))).toEqual(["在 svekit 開啟", "小圖"])
  })

  it("says it in the language shown", () => {
    const shown = (lang: CardState["lang"], imageSize: "large" | "small") =>
      labels(cardReply(view({ state: { ...STATE, lang } }), { image: true, imageSize }))
    expect([shown("ja", "large"), shown("ja", "small")]).toEqual([
      ["画像を小さく"],
      ["画像を大きく"],
    ])
    expect([shown("en", "large"), shown("en", "small")]).toEqual([["Small image"], ["Large image"]])
  })

  it("lets every other control keep the image as it is drawn, reset included", () => {
    const card = view({
      faceCount: 2,
      evolve: { to: "evolved", state: { ...STATE, intId: 1031 } },
      related: related(5),
      printings: [
        { intId: 1030, cardNo: "BP01-030", current: true },
        { intId: 1130, cardNo: "BP01-030a", current: false },
      ],
    })
    const origin: CardState = { intId: 1002, lang: "ja", face: 0 }
    for (const [imageSize, code, other] of [
      ["small", "s", "l"],
      ["large", "l", "s"],
    ] as const) {
      const reply = cardReply(card, { image: true, imageSize, closable: true, origin })
      const all = [...ids(reply), ...selectsOf(reply).map((menu) => menu.custom_id)]
      // Two languages, evolve, face, reset, the two selects, the image button and hide.
      expect(all).toHaveLength(9)
      const size = (id: string) => id.split(":")[2]
      expect(all.filter((id) => !id.startsWith("v3:image:")).map(size)).toEqual(
        Array.from({ length: 8 }, () => code),
      )
      expect(all.filter((id) => id.startsWith("v3:image:")).map(size)).toEqual([other])
    }
  })

  it("is left out when there is no image to draw, and goes with the controls", () => {
    expect(labels(cardReply(view(), site))).toEqual(["在 svekit 開啟"])
    expect(topOf(cardReply(view(), { ...site, image: true, controls: false }))).toEqual([17])
  })
})

describe("the small print above the rows that list other cards", () => {
  const TEXT = 10
  const RULE = 14
  const ROW = 1
  const printings = [
    { intId: 1030, cardNo: "BP01-030", current: true },
    { intId: 1130, cardNo: "BP01-030a", current: false },
    { intId: 1230, cardNo: "BP01-SL30", current: false },
  ]
  /** What follows the rule that starts the controls: the rows and the texts above them. */
  const controls = (card: CardView, lang: CardState["lang"] = "zh-Hant") => {
    const reply = cardReply({ ...card, state: { ...card.state, lang } })
    const shape = shapeOf(reply)
    const below = shape.slice(shape.lastIndexOf(RULE) + 1)
    const count = below.filter((type) => type === TEXT).length
    return { shape: below, captions: count === 0 ? [] : textsOf(reply).slice(-count) }
  }
  const captionsOf = (card: CardView, lang?: CardState["lang"]) => controls(card, lang).captions

  it("names the mentioned cards and the printings, each right above its row", () => {
    const { shape } = controls(view({ related: related(2), printings }))
    // Languages, then a caption and its row twice.
    expect(shape).toEqual([ROW, TEXT, ROW, TEXT, ROW])
    expect(captionsOf(view({ related: related(2), printings }))).toEqual([
      "-# 關聯卡牌",
      "-# 版次（3）",
    ])
  })

  it("counts the mentioned cards once they are a select, which shows one at a time", () => {
    expect(captionsOf(view({ related: related(3) }))).toEqual(["-# 關聯卡牌"])
    expect(captionsOf(view({ related: related(5) }))).toEqual(["-# 關聯卡牌（5）"])
  })

  it("says it in the language shown", () => {
    const card = view({ related: related(4), printings })
    expect(captionsOf(card, "ja")).toEqual(["-# 関連カード（4）", "-# 収録（3）"])
    expect(captionsOf(card, "en")).toEqual(["-# Related cards (4)", "-# Printings (3)"])
  })

  it("is absent with the row it names: one printing, no mentioned card", () => {
    const one = [{ intId: 1030, cardNo: "BP01-030", current: true }]
    expect(controls(view({ printings: one })).shape).toEqual([ROW])
    expect(controls(view({ related: related(1), printings: one })).shape).toEqual([ROW, TEXT, ROW])
    expect(controls(view({ printings })).shape).toEqual([ROW, TEXT, ROW])
  })

  it("goes with the controls when they are taken off", () => {
    const reply = cardReply(view({ related: related(5), printings }), { controls: false })
    expect(textsOf(reply).some((content) => /關聯卡牌|版次/u.test(content))).toBe(false)
    expect(shapeOf(reply).at(-1)).toBe(TEXT)
    expect(footerOf(reply)).toContain("BP01-030")
  })

  it("leaves the reply's own row and the card's own buttons without one", () => {
    const card = view({
      faceCount: 2,
      evolve: { to: "evolved", state: { ...STATE, intId: 1031 } },
    })
    expect(controls(card).shape).toEqual([ROW, ROW])
  })
})

describe("card text", () => {
  const text = (card: CardView) => effectOf(cardReply(card))

  it("draws a rule between the parts the snapshot keeps it in", () => {
    const effect = ["{進化}{コスト1}：これは進化する。\n1枚引く。", "『試作の蝙蝠』フォロワー1/1"]
    const reply = cardReply(view({ effect }))
    expect(effectOf(reply)).toEqual([
      "【進化】【コスト1】：これは進化する。\n1枚引く。",
      "『試作の蝙蝠』フォロワー1/1",
    ])
    expect(shapeOf(reply).slice(0, 6)).toEqual([10, 14, 10, 14, 10, 10])
  })

  it("says so when the card has none or it could not be read", () => {
    expect(text(view({ effect: [] }))).toEqual(["（沒有卡文）"])
    expect(text(view({ effect: null }))).toEqual(["（卡文暫時讀不到）"])
  })

  it("stays within what one message may hold, however long the text and however many its parts", () => {
    const full = view({
      effect: Array.from({ length: 12 }, (_, index) => `${String(index)}：${"長".repeat(700)}`),
      faceCount: 2,
      evolve: { to: "evolved", state: { ...STATE, intId: 1031 } },
      related: related(3),
      printings: Array.from({ length: 30 }, (_, index) => ({
        intId: 1030 + index,
        cardNo: `BP01-${String(30 + index).padStart(3, "0")}`,
        current: index === 0,
      })),
    })
    for (const picture of [
      { image: true, imageSize: "large" },
      { image: true, imageSize: "small" },
      { image: false },
    ] as const) {
      const reply = cardReply(full, {
        ...picture,
        note: "可能是 **試作龍騎士**",
        siteUrl: "https://site.invalid",
        closable: true,
        offersPrices: true,
        origin: { intId: 1002, lang: "ja", face: 0 },
      })
      const length = textsOf(reply).reduce((sum, content) => sum + content.length, 0)
      expect(length).toBeLessThanOrEqual(TEXT_LIMIT)
      expect(length).toBeGreaterThan(TEXT_LIMIT - 10)
      expect(componentsOf(reply).length).toBeLessThanOrEqual(COMPONENT_LIMIT)
      // Four parts at most stand apart; the text is cut where the message is full.
      const parts = effectOf(reply)
      expect(parts.length).toBeLessThanOrEqual(4)
      expect(parts.at(-1)?.endsWith("…")).toBe(true)
      expect(footerOf(reply)).toContain("BP01-030")
    }
  })

  it("lets the last part hold the ones past the fourth", () => {
    const effect = ["一", "二", "三", "四", "五", "六"]
    expect(text(view({ effect }))).toEqual(["一", "二", "三", "四\n\n五\n\n六"])
  })
})

describe("the rows of controls", () => {
  const labels = (row: { components: unknown[] } | undefined) =>
    row?.components.map((item) => (item as Button).label)
  const twoFaced = view({
    faceCount: 2,
    evolve: { to: "evolved", state: { ...STATE, intId: 1031 } },
  })

  it("start in the box with the languages the card has, the only row of a card that adds nothing", () => {
    // This card has no English: a button for it would change nothing.
    const reply = cardReply(view())
    expect(rowsOf(reply).map(labels)).toEqual([["日本語", "繁中"]])
    expect(shapeOf(reply).at(-1)).toBe(1)
    const all = {
      ja: { ...STATE, lang: "ja" },
      en: { ...STATE, lang: "en" },
      "zh-Hant": STATE,
    } as const
    expect(rowsOf(cardReply(view({ languages: all }))).map(labels)).toEqual([
      ["日本語", "English", "繁中"],
    ])
  })

  it("have no row of languages for a card with one, and no rule over nothing", () => {
    const only = view({ languages: { ja: null, en: null, "zh-Hant": STATE } })
    const reply = cardReply(only)
    expect(rowsOf(reply)).toEqual([])
    // The box ends with the small print.
    expect(shapeOf(reply).at(-1)).toBe(10)
    expect(shapeOf(reply).at(-2)).not.toBe(14)
    // What else the card has still comes, under the rule.
    const turned = cardReply(view({ ...only, faceCount: 2 }))
    expect(rowsOf(turned).map(labels)).toEqual([["另一面"]])
    expect(shapeOf(turned).slice(-2)).toEqual([14, 1])
  })

  it("put what is about the reply in a row under the box: the site link and the button that removes them", () => {
    const site = { siteUrl: "https://site.invalid" }
    const reply = cardReply(view(), { ...site, closable: true })
    expect(topOf(reply)).toEqual([17, 1])
    expect(labels(outsideOf(reply))).toEqual(["在 svekit 開啟", "隱藏操作列"])
    expect((outsideOf(reply)?.components.at(-1) as Button).custom_id).toBe(
      "v3:close:l:1030:zh:0:1030:zh:0",
    )
    // The button comes only when asked for (a private reply has none), the link only with a site.
    expect(labels(outsideOf(cardReply(view(), site)))).toEqual(["在 svekit 開啟"])
    expect(labels(outsideOf(cardReply(view(), { closable: true })))).toEqual(["隱藏操作列"])
    expect(topOf(cardReply(view()))).toEqual([17])
    // Taking the controls off takes the row along.
    expect(topOf(cardReply(view(), { ...site, closable: true, controls: false }))).toEqual([17])
  })

  it("leave reset out while only the language differs from where the reply started", () => {
    const has = (card: CardView, origin: CardState) =>
      buttonsOf(cardReply(card, { origin })).some((item) => item.label.startsWith("↺"))
    // The same printing and face, read in another language.
    expect(has(view(), { ...STATE, lang: "ja" })).toBe(false)
    expect(has(view(), STATE)).toBe(false)
    // The EN printing, from a reply that started on the JP one: its 日本語 button leads back.
    const english = view({
      state: { intId: 5030, lang: "en", face: 0 },
      languages: {
        ja: { ...STATE, lang: "ja" },
        en: { intId: 5030, lang: "en", face: 0 },
        "zh-Hant": STATE,
      },
    })
    expect(has(english, STATE)).toBe(false)
    expect(has(english, { ...STATE, lang: "ja" })).toBe(false)
    // Another face, another printing: the language it started in does not lead back there.
    const turned = { ...STATE, face: 1 }
    const back = view({
      state: turned,
      languages: { ja: { ...turned, lang: "ja" }, en: null, "zh-Hant": turned },
    })
    expect(has(back, STATE)).toBe(true)
    expect(has(english, { ...STATE, intId: 1130 })).toBe(true)
    expect(has(view(), { ...STATE, lang: "en", intId: 5030 })).toBe(true)
  })

  it("give the card's own buttons the second row: evolve, other face, and reset once moved", () => {
    expect(rows(twoFaced).map(labels)).toEqual([
      ["日本語", "繁中"],
      ["進化後 ▶", "另一面"],
      ["在 svekit 開啟"],
    ])
    const origin: CardState = { intId: 1002, lang: "ja", face: 0 }
    expect(labels(rows(twoFaced, origin)[1])).toEqual(["進化後 ▶", "另一面", "↺ 重設"])
    // Away from where it started, a card with nothing else still gets the way back.
    expect(labels(rows(view(), origin)[1])).toEqual(["↺ 重設"])
  })

  it("draw the Evolve icon on the button to the other card of the pair when it is uploaded", () => {
    const emoji = new Map([["evolve", "<:sve_evolve_0a1b2c3d:77>"]])
    const pair = (to: "evolved" | "base") =>
      view({ evolve: { to, state: { ...STATE, intId: 1031 } } })
    const first = (card: CardView, table?: typeof emoji) =>
      rowsOf(cardReply(card, table ? { emoji: table } : {}))[1]?.components[0]
    expect(first(pair("evolved"), emoji)).toMatchObject({
      label: "進化後 ▶",
      emoji: { id: "77", name: "sve_evolve_0a1b2c3d" },
    })
    expect(first(pair("base"), emoji)).toMatchObject({
      label: "◀ 進化前",
      emoji: { id: "77", name: "sve_evolve_0a1b2c3d" },
    })
    // Without the emoji the button is its words alone.
    expect(first(pair("evolved"))).toEqual({
      type: 2,
      style: 2,
      label: "進化後 ▶",
      custom_id: "v3:evolve:l:1031:zh:0:1030:zh:0",
    })
  })

  it("give one to three mentioned cards a button each", () => {
    for (const count of [1, 3]) {
      const row = rows(view({ related: related(count) }))[1]
      expect(row?.components).toHaveLength(count)
      expect(row?.components[0]).toEqual({
        type: 2,
        style: 2,
        label: "試作卡 1",
        custom_id: "v3:ref:l:2000:zh:0:1030:zh:0",
      })
    }
  })

  it("draw each mentioned card's class icon on its button or option when it is uploaded", () => {
    const emoji = new Map([
      ["class_dragon", "<:sve_class_dragon_0a1b2c3d:71>"],
      ["class_neutral", "<:sve_class_neutral_0a1b2c3d:72>"],
    ])
    const mentioned = (card: CardView, table = emoji) =>
      rowsOf(cardReply(card, { emoji: table }))[1]?.components
    expect(mentioned(view({ related: related(2) }))?.map((item) => (item as Button).emoji)).toEqual(
      [
        { id: "71", name: "sve_class_dragon_0a1b2c3d" },
        { id: "72", name: "sve_class_neutral_0a1b2c3d" },
      ],
    )
    const menu = mentioned(view({ related: related(4) }))?.[0] as StringSelect
    expect(menu.options.map((option) => option.emoji?.id)).toEqual(["71", "72", "71", "72"])
    // A class whose emoji is missing gets no icon, the others keep theirs.
    const partial = new Map([["class_dragon", "<:sve_class_dragon_0a1b2c3d:71>"]])
    expect(
      mentioned(view({ related: related(2) }), partial)?.map((item) => "emoji" in item),
    ).toEqual([true, false])
  })

  it("add the card number to the buttons when two mentioned cards share a name", () => {
    const [first, second] = related(2)
    if (!first || !second) throw new Error("missing mentioned cards")
    const row = rows(view({ related: [first, { ...second, name: first.name }] }))[1]
    expect(row?.components.map((item) => (item as Button).label)).toEqual([
      "試作卡 1 · BP01-T01",
      "試作卡 1 · BP01-T02",
    ])
  })

  it("put four or more mentioned cards into one select, at most 25", () => {
    const menu = rows(view({ related: related(4) }))[1]?.components[0] as StringSelect
    expect(menu).toMatchObject({
      type: 3,
      custom_id: "v3:ref:l:1030:zh:0:1030:zh:0",
      placeholder: "關聯卡牌",
    })
    expect(menu.options).toEqual([
      { label: "試作卡 1 · BP01-T01", value: "2000:0" },
      { label: "試作卡 2 · BP01-T02", value: "2001:0" },
      { label: "試作卡 3 · BP01-T03", value: "2002:0" },
      { label: "試作卡 4 · BP01-T04", value: "2003:0" },
    ])
    const many = rows(view({ related: related(30) }))[1]?.components[0] as StringSelect
    expect(many.options).toHaveLength(25)
  })

  it("are four rows in the box and one under it, with unique ids, when everything is on at once", () => {
    const full = view({
      faceCount: 2,
      evolve: { to: "evolved", state: { ...STATE, intId: 1031 } },
      related: related(5),
      printings: [
        { intId: 1030, cardNo: "BP01-030", current: true },
        { intId: 1130, cardNo: "BP01-030a", current: false },
      ],
    })
    const all = rows(full)
    // Languages, the card's buttons, mentioned cards, printings; then the reply's own row.
    expect(all).toHaveLength(5)
    expect(shapeOf(cardReply(full)).filter((type) => type === 1)).toHaveLength(4)
    const ids = all.flatMap((row) => row.components).flatMap((item) => item.custom_id ?? [])
    expect(new Set(ids).size).toBe(ids.length)
    for (const id of ids) expect(id.length).toBeLessThanOrEqual(100)
  })

  it("carry the first state through every control, and show reset only away from it", () => {
    const origin: CardState = { intId: 1002, lang: "ja", face: 0 }
    const moved = rows(view({ related: related(1) }), origin)
    const ids = moved.flatMap((row) => row.components).flatMap((item) => item.custom_id ?? [])
    expect(ids.every((id) => id.endsWith(":1002:ja:0"))).toBe(true)
    const reset = (list: typeof moved) =>
      list
        .flatMap((row) => row.components)
        .find((item) => item.custom_id?.startsWith("v3:reset:l:"))
    expect(reset(moved)).toEqual({
      type: 2,
      style: 2,
      label: "↺ 重設",
      custom_id: "v3:reset:l:1002:ja:0:1002:ja:0",
    })
    expect(reset(rows(view({ related: related(1) })))).toBeUndefined()
  })
})

describe("a list of candidates", () => {
  const choices = related(4).map(({ state, name, cardNo }) => ({ state, name, cardNo }))
  const options = {
    lang: "zh-Hant",
    query: "BP01-T0",
    total: 4,
    siteUrl: "https://site.invalid",
    userId: "123456789012345678",
    languages: ["ja", "en", "zh-Hant"],
  } as const

  it("is a box with the candidates and, last, the languages to read them in", () => {
    const reply = choicesReply(choices, { ...options, nameLang: "ja" })
    expect(topOf(reply)).toEqual([17])
    expect(textsOf(reply)).toEqual(["「BP01-T0」有 4 張符合，請選一張："])
    expect(rowsOf(reply).map((row) => row.components.length)).toEqual([2, 2, 3])
    // The same three buttons as on a card, the language shown standing out.
    const japanese: CardState = { ...STATE, lang: "ja" }
    const card = rowsOf(
      cardReply(
        view({
          state: japanese,
          languages: { ja: japanese, en: { ...STATE, lang: "en" }, "zh-Hant": STATE },
        }),
      ),
    )[0]
    const strip = (row: { components: unknown[] } | undefined) =>
      row?.components.map((item) => ({ ...(item as Button), custom_id: "" }))
    expect(strip(rowsOf(reply).at(-1))).toEqual(strip(card))
    expect(
      rowsOf(reply)
        .at(-1)
        ?.components.map((item) => (item as Button).custom_id),
    ).toEqual([
      "v3:list:zh:ja:123456789012345678:BP01-T0",
      "v3:list:zh:en:123456789012345678:BP01-T0",
      "v3:list:zh:zh:123456789012345678:BP01-T0",
    ])
  })

  it("offers only the languages its candidates have, and no row for one alone", () => {
    const labelsOf = (languages: readonly ("ja" | "en" | "zh-Hant")[]) => {
      const reply = choicesReply(choices, { ...options, nameLang: "ja", languages })
      return buttonsOf(reply)
        .filter((item) => item.custom_id?.startsWith("v3:list:"))
        .map((item) => item.label)
    }
    // No card of the list is printed in English: no button that would change nothing.
    expect(labelsOf(["ja", "zh-Hant"])).toEqual(["日本語", "繁中"])
    expect(labelsOf(["zh-Hant", "ja"])).toEqual(["日本語", "繁中"])
    expect(labelsOf(["ja"])).toEqual([])
    const alone = choicesReply(choices, { ...options, nameLang: "ja", languages: ["ja"] })
    expect(topOf(alone)).toEqual([17])
    expect(rowsOf(alone).map((row) => row.components.length)).toEqual([2, 2])
    // A list that is told of no languages, as a price look-up's, has no such row either.
    const { languages: _, ...bare } = options
    expect(rowsOf(choicesReply(choices, bare)).map((row) => row.components.length)).toEqual([2, 2])
  })

  it("shows the candidates in the order the search gave them, the better match first", () => {
    // Later card numbers first, as when the names that start with the text have them.
    const given = choices.toReversed()
    const labels = buttonsOf(choicesReply(given, { ...options, nameLang: "ja" }))
      .filter((item) => item.custom_id?.startsWith("v3:show:"))
      .map((item) => item.label)
    expect(labels).toEqual(given.map((choice) => `${choice.name} · ${choice.cardNo}`))
  })

  it("keeps the rule of one row and a link for more, within the limits of a message", () => {
    const reply = choicesReply(choices.slice(0, 2), {
      ...options,
      total: 23,
      nameLang: "en",
    })
    expect(textsOf(reply)).toEqual([
      "「BP01-T0」有 23 張符合，請選一張：\n還有 21 筆，請再多打幾個字",
    ])
    expect(rowsOf(reply).map((row) => row.components.length)).toEqual([2, 1, 3])
    expect(buttonsOf(reply)[2]).toMatchObject({ style: 5, label: "在 svekit 看全部" })
    expect(buttonsOf(reply).filter((item) => item.style === 1)).toEqual([
      expect.objectContaining({ label: "English", disabled: true }),
    ])
    // Nine candidates in five rows, and the languages: far below 40.
    const full = choicesReply(
      related(9).map(({ state, name, cardNo }) => ({ state, name, cardNo })),
      { ...options, total: 9, nameLang: "ja" },
    )
    expect(rowsOf(full).map((row) => row.components.length)).toEqual([2, 2, 2, 2, 1, 3])
    expect(componentsOf(full)).toHaveLength(20)
  })

  it("has no languages for a query no language button could carry", () => {
    const long = { ...options, query: "試".repeat(80), nameLang: "ja" } as const
    expect(rowsOf(choicesReply(choices, long)).map((row) => row.components.length)).toEqual([2, 2])
  })

  it("opens the card a button names, starting there", () => {
    const reply = choicesReply(choices, { ...options, nameLang: "ja" })
    expect(buttonsOf(reply)[0]).toEqual({
      type: 2,
      style: 2,
      label: "試作卡 1 · BP01-T01",
      custom_id: "v3:show:l:2000:zh:0:2000:zh:0:123456789012345678",
    })
  })

  const sizes = (count: number, total = count) =>
    rowsOf(
      choicesReply(
        related(count).map(({ state, name, cardNo }) => ({ state, name, cardNo })),
        { lang: "zh-Hant", query: "試作", total, siteUrl: "https://site.invalid" },
      ),
    ).map((row) => row.components.length)

  it("are two to a row, in as many rows as that takes", () => {
    expect([2, 3, 4, 5].map((count) => sizes(count))).toEqual([[2], [2, 1], [2, 2], [2, 2, 1]])
    expect([6, 7, 8, 9].map((count) => sizes(count))).toEqual([
      [2, 2, 2],
      [2, 2, 2, 1],
      [2, 2, 2, 2],
      [2, 2, 2, 2, 1],
    ])
  })

  it("keep to one row, and the site link in the next, when only the first of many are offered", () => {
    const reply = choicesReply(
      related(2).map(({ state, name, cardNo }) => ({ state, name, cardNo })),
      { lang: "zh-Hant", query: "試作", total: 23, siteUrl: "https://site.invalid" },
    )
    expect(textsOf(reply)).toEqual(["「試作」有 23 張符合，請選一張：\n還有 21 筆，請再多打幾個字"])
    expect(rowsOf(reply).map((row) => row.components.length)).toEqual([2, 1])
    expect(rowsOf(reply)[1]?.components.at(-1)).toMatchObject({
      style: 5,
      label: "在 svekit 看全部",
      url: "https://site.invalid/cards?q=%E8%A9%A6%E4%BD%9C",
    })
  })
})

describe("a reply that is one line of text", () => {
  it("is a single text outside any box", () => {
    expect(plainReply("找不到「zzzzzz」")).toEqual({
      components: [{ type: 10, content: "找不到「zzzzzz」" }],
      allowed_mentions: { parse: [] },
    })
  })
})
