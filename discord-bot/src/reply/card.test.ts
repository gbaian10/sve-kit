import { describe, expect, it } from "bun:test"

import type { AnnotatedText, SelectedText } from "../../../web/src/data/annotated-text"
import type { JsonObject } from "../../../web/src/data/format-v3/json"
import { isTokenDefinition, listedNumber } from "./card"

// The shape the snapshot gives a section of card text: the unit's text, and annotations that
// mark the card name, the vocabulary terms (class, type) and the glossary terms (traits) in it.

const CONCEPTS: JsonObject[] = [
  { id: "term:name.forest_bat", category: "card_name", explanations: [], card_ids: ["c:bat"] },
  { id: "term:trait.vampire", category: "trait", explanations: [], card_ids: [] },
  { id: "term:keyword.storm", category: "keyword", explanations: [], card_ids: [] },
]
const selected = (shown: AnnotatedText): SelectedText => ({
  original: shown,
  concepts: CONCEPTS,
  explanations: [],
  cards: [],
})
type Mark = readonly [kind: "name" | "class" | "type" | "trait" | "keyword", word: string]
const REFERENCE: Record<Mark[0], JsonObject> = {
  name: { kind: "card_name", term_id: "term:name.forest_bat" },
  class: { kind: "vocabulary", key: ["class", "nightmare"] },
  type: { kind: "vocabulary", key: ["type", "follower"] },
  trait: { kind: "glossary", key: "term:trait.vampire" },
  keyword: { kind: "glossary", key: "term:keyword.storm" },
}
function annotated(text: string, marks: readonly Mark[]): AnnotatedText {
  return {
    unit: { id: "t", lang: "ja", text },
    annotation: {
      id: "ann",
      text_unit_id: "t",
      // Every place the word stands is one occurrence of its own, as in the snapshot.
      occurrences: marks.flatMap(([kind, word]) =>
        [...text.matchAll(new RegExp(word, "gu"))].map((found) => ({
          reference: REFERENCE[kind],
          ranges: [{ start: found.index, end: found.index + word.length }],
          bold: true,
        })),
      ),
    },
  }
}
const check = (text: string, marks: readonly Mark[]) => {
  const shown = annotated(text, marks)
  return isTokenDefinition(shown, selected(shown))
}

const BAT = "『フォレストバット』{ナイトメア}吸血鬼・フォロワー{コスト1}{攻撃力}1/{体力}1"
const BAT_MARKS: readonly Mark[] = [
  ["name", "フォレストバット"],
  ["class", "ナイトメア"],
  ["trait", "吸血鬼"],
  ["type", "フォロワー"],
]

describe("the number a printing is listed under", () => {
  it("is its card number, else the code printed on it, else the site's words for none", () => {
    expect(listedNumber({ cardNo: "BP01-002", printedCode: "X-1" }, "ja")).toBe("BP01-002")
    expect(listedNumber({ cardNo: "", printedCode: "X-1" }, "ja")).toBe("X-1")
    expect(
      (["zh-Hant", "ja", "en"] as const).map((lang) =>
        listedNumber({ cardNo: "", printedCode: null }, lang),
      ),
    ).toEqual(["無卡號", "番号なし", "No card number"])
  })
})

describe("a token definition line", () => {
  it("is a card name with class, traits, type, cost and stats and nothing else", () => {
    expect(check(BAT, BAT_MARKS)).toBe(true)
    expect(
      check("『叢林蝙蝠』{夜魔}吸血鬼・從者{消費1}{攻擊力}1/{生命值}1", [
        ["name", "叢林蝙蝠"],
        ["class", "夜魔"],
        ["trait", "吸血鬼"],
        ["type", "從者"],
      ]),
    ).toBe(true)
    // Two tokens defined in one section.
    expect(check(`${BAT}\n${BAT.replace("1/", "2/")}`, BAT_MARKS)).toBe(true)
  })

  it("is not one once the token has any wording of its own", () => {
    // A keyword ability, in brackets or as an icon, and a sentence after the stats.
    expect(check(`${BAT}【疾走】`, BAT_MARKS)).toBe(false)
    expect(check(`${BAT}{ファンファーレ}1枚引く。`, BAT_MARKS)).toBe(false)
    expect(check(`${BAT}【疾走】`, [...BAT_MARKS, ["keyword", "疾走"]])).toBe(false)
  })

  it("is not an ordinary effect, however short or however well annotated", () => {
    expect(check("{進化}{コスト1}：これは進化する。", [])).toBe(false)
    expect(check("1枚引く。", [])).toBe(false)
    // Nothing but icons and digits, but no card is named.
    expect(check("{コスト1}{攻撃力}1/{体力}1", [])).toBe(false)
    expect(check("『フォレストバット』1枚をEXエリアに置く。", [["name", "フォレストバット"]])).toBe(
      false,
    )
  })

  it("needs the annotations: without them the line counts as ordinary text", () => {
    const bare: AnnotatedText = { unit: { id: "t", lang: "ja", text: BAT }, annotation: null }
    expect(isTokenDefinition(bare, selected(bare))).toBe(false)
  })
})
