import { describe, expect, it } from "bun:test"

import { allowedErrors, editDistance, foldName, nameParts, nameSimilarity } from "./fuzzy"

const chars = (text: string) => Array.from(foldName(text))

describe("typo matching", () => {
  it("reads hiragana as katakana on top of the search normalization", () => {
    expect(foldName("ごぶりん ぷりんせす")).toBe("ゴブリンプリンセス")
    expect(foldName("Ｇｏｂｌｉｎ-Princess")).toBe("goblinprincess")
  })

  it("counts substitutions, insertions, deletions and adjacent swaps as one error each", () => {
    expect(editDistance(chars("哥布林工主"), chars("哥布林公主"), 3)).toBe(1)
    expect(editDistance(chars("Gobiln Princess"), chars("Goblin Princess"), 3)).toBe(1)
    expect(editDistance(chars("ゴブリプリンセス"), chars("ゴブリンプリンセス"), 3)).toBe(1)
    expect(editDistance(chars("abc"), chars("abc"), 0)).toBe(0)
    // Past the bound the exact distance is not needed, only that it is exceeded.
    expect(editDistance(chars("ドラゴンクエスト"), chars("ドラゴンクロー"), 2)).toBe(3)
    expect(editDistance(chars("ab"), chars("abcdef"), 2)).toBe(3)
  })

  it("allows more errors for longer input, starting at a length that depends on the script", () => {
    const allowed = (text: string) => allowedErrors(chars(text))
    // Kanji from three characters, kana from four, Latin letters from five.
    expect(["哥布", "哥布林", "ゴブリ", "ゴブリン", "gobl", "gobli"].map(allowed)).toEqual([
      0, 1, 0, 1, 0, 1,
    ])
    const long = (length: number) => allowedErrors(Array.from({ length }, () => "a"))
    expect([7, 8, 12, 13, 30].map(long)).toEqual([1, 2, 2, 3, 3])
  })

  it("offers a name only within the error allowance, scored by how alike the two are", () => {
    expect(nameSimilarity(chars("哥布林工主"), chars("哥布林公主"))).toBeCloseTo(0.8)
    expect(nameSimilarity(chars("ごぶりんぷりんせす"), chars("ゴブリンプリンセス"))).toBe(1)
    expect(nameSimilarity(chars("妖精螢光"), chars("妖精螢火"))).toBe(0.75)
    expect(nameSimilarity(chars("哥布森"), chars("哥布林"))).toBeCloseTo(0.667)
    // Two errors in five characters.
    expect(nameSimilarity(chars("哥布林工主"), chars("哥布林王"))).toBeNull()
    // Too short to guess from, and too short to be guessed.
    expect(nameSimilarity(chars("哥布"), chars("哥布"))).toBeNull()
    expect(nameSimilarity(chars("哥布森"), chars("哥布"))).toBeNull()
    expect(nameSimilarity(chars("アリザ"), chars("アリサ"))).toBeNull()
    expect(nameSimilarity(chars("gode"), chars("gold"))).toBeNull()
  })

  it("splits a name into the parts typed on their own: the character after a title, single words", () => {
    const parts = (text: string) => nameParts(text).map((part) => part.join(""))
    expect(parts("侮蔑絕傑‧嘉魯蜜兒")).toEqual(["侮蔑絕傑", "嘉魯蜜兒"])
    expect(parts("侮蔑の絶傑・ガルミーユ")).toEqual(["侮蔑ノ絶傑", "ガルミーユ"])
    // Phrases between punctuation and their words; nothing under three characters.
    expect(parts("Galmieux, Omen of Disdain")).toEqual([
      "galmieux",
      "omenofdisdain",
      "omen",
      "disdain",
    ])
    expect(parts("六龍之「翠」‧伊維亞")).toEqual(["六龍之", "伊維亞"])
    // A name of one part has none besides itself.
    expect(parts("哥布林")).toEqual([])
    expect(parts("Goblin")).toEqual([])
  })
})
