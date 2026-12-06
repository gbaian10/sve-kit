import { describe, expect, it } from "vitest"

import type { TextLang } from "../../../web/src/domain/search"
import { CARDS, testRecords } from "../test-utils/cards"
import { compareCardNo, lookup, type LookupResult } from "./lookup"

const records = testRecords()
const find = (text: string) => lookup(records, text)

function card(result: LookupResult) {
  if (result.kind !== "card") throw new Error(`expected one card, got ${result.kind}`)
  return result
}
function choices(result: LookupResult) {
  if (result.kind !== "choices") throw new Error(`expected choices, got ${result.kind}`)
  return result
}
const ids = (result: LookupResult) => choices(result).hits.map((hit) => hit.cardId)

describe("query rules", () => {
  it("answers a card number with that printing, however loosely it is typed", () => {
    for (const text of ["BP04-124", "bp04 124", "ＢＰ０４－１２４"]) {
      const result = card(find(text))
      expect(result).toMatchObject({ layer: 1, certain: true })
      expect(result.hit).toEqual({
        cardId: "c:princess",
        printingId: "p:BP04-124",
        region: "jp",
        lang: "zh-Hant",
      })
    }
    expect(card(find("BP04-124EN")).hit).toMatchObject({
      printingId: "p:BP04-124EN",
      region: "en",
      lang: "en",
    })
    expect(card(lookup(records, "BP04-124", { defaultLang: "ja" })).hit.lang).toBe("ja")
  })

  it("reads a name spelled the same in two languages as the reader's", () => {
    const shared = testRecords([
      {
        id: "concentration",
        ja: "精神統一",
        zh: "精神統一",
        en: "Concentration",
        jp: ["BP04-049"],
        enNos: ["BP04-049EN"],
      },
    ])
    const hitOf = (text: string, defaultLang?: TextLang) =>
      card(lookup(shared, text, defaultLang === undefined ? {} : { defaultLang })).hit
    // Typed whole, in part, and a character off.
    for (const text of ["精神統一", "精神統", "精神統二"]) {
      expect(hitOf(text)).toMatchObject({ cardId: "c:concentration", lang: "zh-Hant" })
      expect(hitOf(text, "zh-Hant").lang).toBe("zh-Hant")
      expect(hitOf(text, "ja").lang).toBe("ja")
      // The reader's language is neither: the first the catalog lists.
      expect(hitOf(text, "en").lang).toBe("ja")
    }
    // A name of one language alone says which was typed, whoever reads.
    expect(hitOf("Concentration", "ja")).toMatchObject({ region: "en", lang: "en" })
    expect(card(lookup(records, "ゴブリンプリンセス", { defaultLang: "en" })).hit.lang).toBe("ja")
  })

  it("resolves a shared evolved name before displaying the base card", () => {
    const pair = testRecords([
      {
        id: "base",
        ja: "試作兵",
        zh: "試作士兵",
        en: "Unit",
        jp: ["BP01-010"],
        enNos: ["BP01-010EN"],
      },
      {
        id: "evolved",
        ja: "守備隊長",
        zh: "守備隊長",
        en: "Unit",
        jp: ["BP01-011"],
        enNos: ["BP01-011EN"],
        evolved: true,
      },
    ])
    expect(card(lookup(pair, "守備隊長", { defaultLang: "zh-Hant" })).hit).toMatchObject({
      cardId: "c:base",
      printingId: "p:BP01-010",
      lang: "zh-Hant",
    })
  })

  it("opens a name spelled the same on both printings as its reader reads cards", () => {
    // C.C. is that card's name in every language; New Wave in Chinese and English, not Japanese.
    const alike = testRecords([
      { id: "cc", ja: "C.C.", zh: "C.C.", en: "C.C.", jp: ["BP04-LD01"], enNos: ["BP04-LD01EN"] },
      {
        id: "wave",
        ja: "ニューウェーブ",
        zh: "New Wave",
        en: "New Wave",
        jp: ["CP02-104"],
        enNos: ["CP02-104EN"],
      },
    ])
    const hitOf = (text: string, defaultLang: TextLang) =>
      card(lookup(alike, text, { defaultLang })).hit
    for (const [id, number] of [
      ["cc", "BP04-LD01"],
      ["wave", "CP02-104"],
    ] as const)
      // Typed whole and, the longer name, in part and a character off.
      for (const text of id === "cc" ? ["C.C."] : ["New Wave", "New W", "New Wive"]) {
        expect(hitOf(text, "en")).toEqual({
          cardId: `c:${id}`,
          printingId: `p:${number}EN`,
          region: "en",
          lang: "en",
          matched: id === "cc" ? "C.C." : "New Wave",
          matchedLang: id === "cc" ? "ja" : "zh-Hant",
        })
        for (const reader of ["ja", "zh-Hant"] as const)
          expect(hitOf(text, reader)).toMatchObject({
            printingId: `p:${number}`,
            region: "jp",
            lang: reader,
          })
      }
    // A name of one language alone says which was typed, whoever reads.
    expect(hitOf("ニューウェーブ", "en")).toMatchObject({ region: "jp", lang: "ja" })
  })

  it("lists the same cards in the same order, whoever asks", () => {
    // Made-up names, numbered in opposite orders in the two catalogs.
    const clubs = (name: (lang: string, index: number) => string) =>
      testRecords(
        Array.from({ length: 10 }, (_, index) => ({
          id: `club-${String(index)}`,
          ja: name("J", index),
          zh: name("Z", index),
          en: name("E", index),
          jp: [`BP01-0${String(10 + index)}`],
          enNos: [`BP01-0${String(30 - index)}EN`],
        })),
      )
    const offered = (records: ReturnType<typeof testRecords>, reader: TextLang) =>
      choices(lookup(records, "Club", { defaultLang: reader })).hits.map((hit) => hit.printingId)
    // Names of one language each: Japanese is the first that matches, so the JP printing it is.
    const apart = clubs((lang, index) => `Club ${lang}${String(index)}`)
    for (const reader of ["ja", "zh-Hant", "en"] as const)
      expect(offered(apart, reader)).toEqual(["p:BP01-010", "p:BP01-011"])
    // One spelling in every language: the reader's printing of the same two cards.
    const alike = clubs((_, index) => `Club ${String(index)}`)
    expect(offered(alike, "ja")).toEqual(["p:BP01-010", "p:BP01-011"])
    expect(offered(alike, "zh-Hant")).toEqual(["p:BP01-010", "p:BP01-011"])
    expect(offered(alike, "en")).toEqual(["p:BP01-030EN", "p:BP01-029EN"])
  })

  it("answers a whole name in any language with one card, in that language", () => {
    expect(card(find("ゴブリンプリンセス"))).toMatchObject({
      layer: 2,
      certain: true,
      hit: { cardId: "c:princess", printingId: "p:BP04-124", region: "jp", lang: "ja" },
    })
    // English names and EN card numbers exist only in the EN catalog.
    expect(card(find("Goblin Princess"))).toMatchObject({
      layer: 2,
      certain: true,
      hit: { cardId: "c:princess", printingId: "p:BP04-124EN", region: "en", lang: "en" },
    })
    expect(card(find("哥布林公主")).hit).toMatchObject({
      printingId: "p:BP04-124",
      region: "jp",
      lang: "zh-Hant",
      matched: "哥布林公主",
    })
  })

  it("prefers a whole-name match over the cards that merely contain it", () => {
    // Several names contain ゴブリン; the card named exactly that must stay reachable.
    expect(card(find("ゴブリン")).hit).toMatchObject({
      cardId: "c:goblin",
      printingId: "p:BP01-171",
    })
    expect(card(find("goblin")).hit).toMatchObject({ cardId: "c:goblin", region: "en", lang: "en" })
  })

  it("answers a single partial match as a guess", () => {
    const result = card(find("プリンセスキ"))
    expect(result).toMatchObject({ layer: 3, certain: false })
    expect(result.hit).toMatchObject({ cardId: "c:kiss", lang: "ja", matched: "プリンセスキス" })
    // A card-number prefix that leaves one card (the pair BP04-124/125) is a guess too.
    expect(card(find("BP04-12"))).toMatchObject({
      layer: 3,
      certain: false,
      hit: { cardId: "c:princess", printingId: "p:BP04-124", lang: "zh-Hant" },
    })
  })

  it("lists two to four matches in full", () => {
    const result = choices(find("キ"))
    expect(result).toMatchObject({ layer: 3, total: 2 })
    expect(ids(result)).toEqual(["c:kiss", "c:king"])
  })

  it("lists up to nine matches in full, name prefixes before names that contain the text", () => {
    const zh = choices(find("公主"))
    expect(zh.total).toBe(5)
    // Within each, by the card number shown: BP03-030, CP04-036, CP04-PR16, PCS01-048.
    expect(ids(zh)).toEqual(["c:kiss", "c:strike", "c:sword", "c:knight", "c:princess"])
    expect(zh.hits.every((hit) => hit.lang === "zh-Hant" && hit.region === "jp")).toBe(true)
    const en = choices(find("princess"))
    expect(en.total).toBe(5)
    // CP04-036EN, CP04-113EN, CP04-PR16EN; then the names that only contain it.
    expect(ids(en)).toEqual(["c:strike", "c:knight", "c:sword", "c:kiss", "c:princess"])
    expect(en.hits.every((hit) => hit.lang === "en" && hit.region === "en")).toBe(true)
    expect(choices(lookup(records, "princess", { choiceLimit: 2 })).hits).toHaveLength(2)
  })

  it("offers, of ten or more, the two names that start with what was typed", () => {
    // Ten made-up cards whose names only contain 公主, all with earlier numbers than the real
    // ones that start with it: by card number alone the first row would be two of these.
    const crowded = testRecords([
      ...CARDS,
      ...Array.from({ length: 10 }, (_, at) => {
        const number = String(at + 1).padStart(3, "0")
        return {
          id: `guard-${number}`,
          ja: `試験${number}のプリンセス`,
          zh: `測試${number}的公主`,
          en: `Sample ${number} of the Princess`,
          jp: [`BP01-${number}`],
          enNos: [`BP01-${number}EN`],
        }
      }),
    ])
    const zh = choices(lookup(crowded, "公主"))
    expect(zh.total).toBe(15)
    expect(ids(zh)).toEqual(["c:kiss", "c:strike"])
    expect(ids(lookup(crowded, "プリンセス"))).toEqual(["c:kiss", "c:strike"])
    // English: Kiss of the Princess only contains the word.
    expect(ids(lookup(crowded, "princess"))).toEqual(["c:strike", "c:knight"])
    // Autocomplete lists more of the same order: the list a message shows is its first two.
    const suggested = choices(lookup(crowded, "公主", { choiceLimit: 25 }))
    expect(ids(suggested).slice(0, 5)).toEqual([
      "c:kiss",
      "c:strike",
      "c:sword",
      "c:knight",
      "c:guard-001",
    ])
    expect(ids(suggested).slice(0, 2)).toEqual(ids(zh))
  })

  it("lists equally good matches by card number, whatever order the catalog has them in", () => {
    // The numbers of a leader set, in the scrambled order a catalog can hold them.
    const numbers = ["LD04", "LD02", "LD10", "LD07", "LD09", "LD01", "LD08", "LD05", "LD03"]
    const scrambled = testRecords([
      ...CARDS,
      ...numbers.map((number) => ({
        id: `leader-${number}`,
        ja: `試験リーダー${number}`,
        zh: `測試主戰者${number}`,
        en: `Sample Leader ${number}`,
        jp: [`CP04-${number}`],
        enNos: [],
      })),
    ])
    const sorted = ["LD01", "LD02", "LD03", "LD04", "LD05", "LD07", "LD08", "LD09", "LD10"]
    // A card-number prefix: the number of the printing that matched.
    const byNumber = choices(lookup(scrambled, "CP04-LD"))
    expect(byNumber.hits.map((hit) => hit.printingId)).toEqual(
      sorted.map((number) => `p:CP04-${number}`),
    )
    // A name: the number of the printing the card opens as, the one its button shows.
    const byName = choices(lookup(scrambled, "測試主戰者"))
    expect(ids(byName)).toEqual(sorted.map((number) => `c:leader-${number}`))
    // The first of more are the first of that order, plain numbers before lettered.
    const first = choices(lookup(scrambled, "CP04", { choiceLimit: 4 }))
    expect(first.total).toBeGreaterThan(9)
    expect(first.hits.map((hit) => hit.printingId)).toEqual([
      "p:CP04-036",
      "p:CP04-113EN",
      "p:CP04-LD01",
      "p:CP04-LD02",
    ])
  })

  it("lists all typo matches by card number in replies and autocomplete", () => {
    const catalog = testRecords([
      { id: "longer", ja: "", zh: "", en: "abcdefgxh", jp: [], enNos: ["BP01-002EN"] },
      { id: "shorter", ja: "", zh: "", en: "abcdefgx", jp: [], enNos: ["BP01-001EN"] },
    ])
    for (const options of [{}, { choiceLimit: 25 }]) {
      const result = choices(lookup(catalog, "abcdefgh", options))
      expect(result.layer).toBe(4)
      expect(ids(result)).toEqual(["c:shorter", "c:longer"])
    }
  })

  it("compares card numbers as a reader counts them: digits by value, the rest as printed", () => {
    const sorted = (numbers: string[]) => numbers.toSorted(compareCardNo)
    expect(sorted(["BP10-001", "BP02-010", "BP02-002", "BP02-002EN"])).toEqual([
      "BP02-002",
      "BP02-002EN",
      "BP02-010",
      "BP10-001",
    ])
    expect(sorted(["PR-445", "PR-9", "PR-10"])).toEqual(["PR-9", "PR-10", "PR-445"])
    // Plain numbers come before the lettered ones of the same set.
    expect(sorted(["BP01-T15", "BP01-SL01", "BP01-171", "BP01-030a", "BP01-030"])).toEqual([
      "BP01-030",
      "BP01-030a",
      "BP01-171",
      "BP01-SL01",
      "BP01-T15",
    ])
    expect(compareCardNo("BP01-001", "BP01-001")).toBe(0)
  })

  it("lists the first row, two, of ten or more", () => {
    // Made-up names: only how many match matters here.
    const sample = (count: number) =>
      testRecords([
        ...CARDS,
        ...Array.from({ length: count }, (_, index) => ({
          id: `sample-${String(index)}`,
          ja: `試験カード${String(index)}`,
          zh: `測試卡${String(index)}`,
          en: `Sample Card ${String(index)}`,
          jp: [`BP99-0${String(index)}0`],
          enNos: [],
        })),
      ])
    const nine = choices(lookup(sample(9), "試験カード"))
    expect(nine).toMatchObject({ total: 9 })
    expect(nine.hits).toHaveLength(9)
    const ten = choices(lookup(sample(10), "試験カード"))
    expect(ten).toMatchObject({ total: 10 })
    expect(ids(ten)).toEqual(["c:sample-0", "c:sample-1"])
  })

  it("guesses a misspelt name only when nothing matched", () => {
    expect(card(find("哥布林工主"))).toMatchObject({
      layer: 4,
      certain: false,
      hit: { cardId: "c:princess", lang: "zh-Hant", matched: "哥布林公主" },
    })
    expect(card(find("ごぶりんぷりんせす"))).toMatchObject({
      layer: 4,
      certain: false,
      hit: { cardId: "c:princess", region: "jp", lang: "ja", matched: "ゴブリンプリンセス" },
    })
    expect(card(find("Gobiln Princess")).hit).toMatchObject({
      cardId: "c:princess",
      region: "en",
      lang: "en",
      matched: "Goblin Princess",
    })
    // Four names are one character away: they are offered, not guessed between.
    const result = choices(find("哥布林公王"))
    expect(result).toMatchObject({ layer: 4, total: 4 })
    expect(ids(result)).toEqual(["c:princess", "c:king", "c:queen", "c:emperor"])
  })

  it("finds nothing for unrelated text, text too short to guess from, or no text", () => {
    for (const text of ["ドラゴンクエスト", "ピカチュウ", "asdfgh", "青眼白龍", "王主", "", "   "])
      expect(find(text)).toEqual({ kind: "none", query: text.trim() })
  })
})

describe("a character's name typed without the title, with a character wrong", () => {
  const titled = testRecords([
    ...CARDS,
    ...[
      [
        "omen",
        "侮蔑の絶傑・ガルミーユ",
        "侮蔑絕傑‧嘉魯蜜兒",
        "Galmieux, Omen of Disdain",
        "BP05-052",
      ],
      [
        "fifth",
        "第五の絶傑・ガルミーユ",
        "第五絕傑‧嘉魯蜜兒",
        "Galmieux, the Fifth Omen",
        "BP10-LD05",
      ],
      [
        "ardent",
        "烈絶の侮蔑・ガルミーユ",
        "烈絕侮蔑‧嘉魯蜜兒",
        "Galmieux, Ardent Disdain",
        "BP15-057",
      ],
    ].map(([id, ja, zh, en, cardNo]) => ({
      id: id!,
      ja: ja!,
      zh: zh!,
      en: en!,
      jp: [cardNo!],
      enNos: [`${cardNo!}EN`],
    })),
  ])
  const all = ["c:omen", "c:fifth", "c:ardent"]

  it("finds every card of that character, in each language", () => {
    for (const [text, lang] of [
      ["嘉魯密兒", "zh-Hant"],
      ["ガルミユ", "ja"],
      ["がるみーゆう", "ja"],
      ["Galmiuex", "en"],
      ["garmieux", "en"],
    ] as const) {
      const result = choices(lookup(titled, text))
      expect(result).toMatchObject({ layer: 4, total: 3 })
      // Listed by card number, like any equally good matches.
      expect(ids(result)).toEqual(all)
      expect(result.hits.every((hit) => hit.lang === lang)).toBe(true)
    }
  })

  it("stays behind the name typed right, which the cards contain", () => {
    expect(choices(lookup(titled, "嘉魯蜜兒"))).toMatchObject({ layer: 3, total: 3 })
    expect(choices(lookup(titled, "Galmieux"))).toMatchObject({ layer: 3, total: 3 })
  })

  it("does not guess from input too short for its script", () => {
    // Three kanji may have one wrong; three kana or four letters may not.
    expect(card(lookup(titled, "哥布森")).hit.cardId).toBe("c:goblin")
    expect(lookup(titled, "ガルミ").kind).not.toBe("none")
    expect(lookup(titled, "ゴブソ").kind).toBe("none")
    expect(lookup(titled, "omne").kind).toBe("none")
    expect(lookup(titled, "嘉魯").kind).toBe("choices")
    expect(lookup(titled, "嘉盧").kind).toBe("none")
  })
})

describe("base and evolved cards of one name", () => {
  it("count as one result and answer with the base card", () => {
    for (const text of ["ゴブリンプリンセス", "Goblin Princess", "哥布林公主", "哥布林工主"])
      expect(card(find(text)).hit.cardId).toBe("c:princess")
    expect(records.byId.get("c:princess")).toMatchObject({ evolvedId: "c:princess-evo" })
    expect(records.byId.get("c:princess-evo")).toMatchObject({ baseId: "c:princess" })
    // Listed among other cards, each pair still takes one slot (seven cards, five results).
    expect(choices(find("ブリン")).total).toBe(5)
  })

  it("answer with the evolved card itself when its card number is typed", () => {
    expect(card(find("BP04-125"))).toMatchObject({
      layer: 1,
      certain: true,
      hit: { cardId: "c:princess-evo", printingId: "p:BP04-125" },
    })
    expect(card(find("bp04-125en")).hit).toMatchObject({ cardId: "c:princess-evo", region: "en" })
  })

  it("show the evolved card when no base card shares its name", () => {
    const lone = testRecords(CARDS.filter((item) => item.id !== "princess"))
    expect(card(lookup(lone, "ゴブリンプリンセス")).hit.cardId).toBe("c:princess-evo")
    expect(lone.byId.get("c:princess-evo")?.baseId).toBeUndefined()
  })

  it("stay separate when the name has more than one base card, so nothing is guessed", () => {
    const twin = {
      ...CARDS.find((item) => item.id === "princess")!,
      id: "princess-2",
      jp: ["BP22-001"],
      enNos: [],
    }
    const ambiguous = testRecords([...CARDS, twin])
    expect(ambiguous.byId.get("c:princess-evo")?.baseId).toBeUndefined()
    expect(ambiguous.byId.get("c:princess")?.evolvedId).toBeUndefined()
    expect(choices(lookup(ambiguous, "ゴブリンプリンセス")).total).toBe(3)
  })
})
