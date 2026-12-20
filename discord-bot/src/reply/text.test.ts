import { describe, expect, it } from "bun:test"

import { cardTextToMarkdown, escapeLabel, escapeMarkdown, truncate } from "./text"

describe("card text for Discord", () => {
  it("writes markers as the text they stand for, in each language's spelling", () => {
    expect(cardTextToMarkdown("{進化}{コスト1}：これは進化する。")).toBe(
      "【進化】【コスト1】：これは進化する。",
    )
    expect(cardTextToMarkdown("{進化}{消費1}：這張卡片進化。\n{入場曲}抽1張卡片。")).toBe(
      "【進化】【消費1】：這張卡片進化。\n【入場曲】抽1張卡片。",
    )
    // EN markers name an icon file and carry their own bracketed alt.
    expect(cardTextToMarkdown("{icon_evolve|[evolve]}{icon_cost01|[cost01]}: Evolve this.")).toBe(
      "[evolve][cost01]: Evolve this.",
    )
    expect(cardTextToMarkdown("{攻撃力}+1/{体力}+1。《ファンファーレ》")).toBe(
      "【攻撃力】+1/【体力】+1。《ファンファーレ》",
    )
    // A cost the site has no crystal for is still a cost here.
    expect(cardTextToMarkdown("{コスト12}")).toBe("【コスト12】")
  })

  it("writes a marker as its emoji when that emoji is uploaded, and as text otherwise", () => {
    const emoji = new Map([
      ["evolve", "<:sve_evolve_0a1b2c3d:11>"],
      ["cost_1", "<:sve_cost_1_0a1b2c3d:12>"],
      ["cost_x", "<:sve_cost_x_0a1b2c3d:13>"],
      ["royal", "<:sve_royal_0a1b2c3d:14>"],
    ])
    expect(cardTextToMarkdown("{進化}{コスト1}：これは進化する。{ファンファーレ}", emoji)).toBe(
      "<:sve_evolve_0a1b2c3d:11><:sve_cost_1_0a1b2c3d:12>：これは進化する。【ファンファーレ】",
    )
    expect(cardTextToMarkdown("{icon_evolve|[evolve]}{COST X|[costX]} 《ロイヤル》", emoji)).toBe(
      "<:sve_evolve_0a1b2c3d:11><:sve_cost_x_0a1b2c3d:13> <:sve_royal_0a1b2c3d:14>",
    )
    // No crystal exists above 10, and the wide Quick and UB labels are never emojis.
    const every = { get: (base: string) => `<:${base}:1>` }
    expect(cardTextToMarkdown("{コスト12}{クイック}", every)).toBe("【コスト12】【クイック】")
  })

  it("keeps unknown markers and plain text as they are", () => {
    expect(cardTextToMarkdown("{未知}の{ATK}")).toBe("{未知}の{ATK}")
    expect(cardTextToMarkdown("")).toBe("")
  })

  it("escapes what Discord would read as formatting", () => {
    expect(escapeMarkdown("*bold* _it_ ~s~ `c` |x| a\\b")).toBe(
      "\\*bold\\* \\_it\\_ \\~s\\~ \\`c\\` \\|x\\| a\\\\b",
    )
    expect(escapeMarkdown("# title\n> quote\n- item\n1. one\nmid - dash # hash")).toBe(
      "\\# title\n\\> quote\n\\- item\n\\1. one\nmid - dash # hash",
    )
    expect(cardTextToMarkdown("- {進化}*")).toBe("\\- 【進化】\\*")
  })

  it("also escapes what would start a link or a mention in text from outside", () => {
    expect(escapeLabel("[a](b) <@1> *x* c\\d")).toBe("\\[a\\](b) \\<@1\\> \\*x\\* c\\\\d")
    expect(escapeLabel("> name")).toBe("\\> name")
    expect(escapeLabel("# name")).toBe("\\# name")
  })

  it("truncates on a code point and marks the cut", () => {
    expect(truncate("short", 10)).toBe("short")
    expect(truncate("0123456789", 5)).toBe("0123…")
    expect(truncate("😀😀😀", 4)).toBe("😀…")
    // Half an emoji reference would show as its source text.
    expect(truncate("ab<:sve_evolve_0a1b2c3d:11>cd", 12)).toBe("ab…")
    expect(truncate("ab<:sve_evolve_0a1b2c3d:11>cd", 28)).toBe("ab<:sve_evolve_0a1b2c3d:11>…")
  })
})
