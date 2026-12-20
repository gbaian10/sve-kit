import { describe, expect, it } from "bun:test"

import { parseCardQueries } from "./parse"

describe("[[…]] references", () => {
  it("finds every reference of a message in order, trimmed and without repeats", () => {
    expect(
      parseCardQueries("打得出 [[ゴブリンプリンセス]] 嗎？還是 [[ BP04-124 ]]、[[bp04-124]]"),
    ).toEqual({ queries: ["ゴブリンプリンセス", "BP04-124"], ignored: 0 })
    expect(parseCardQueries("no brackets here [single] [[]] [[   ]]").queries).toEqual([])
  })

  it("leaves an escaped reference and anything inside code alone", () => {
    expect(parseCardQueries("\\[[not a card]] and [[Goblin Princess]]").queries).toEqual([
      "Goblin Princess",
    ])
    expect(
      parseCardQueries("`[[inline]]` ``[[double]]`` ```\n[[fenced]]\n``` [[公主]]").queries,
    ).toEqual(["公主"])
    expect(parseCardQueries("```\n[[unterminated fence]]").queries).toEqual([])
  })

  it("answers at most the limit and counts the rest", () => {
    expect(parseCardQueries("[[a1]] [[b2]] [[c3]] [[d4]] [[e5]]")).toEqual({
      queries: ["a1", "b2", "c3"],
      ignored: 2,
    })
    expect(parseCardQueries("[[a1]] [[b2]]", { limit: 1 })).toEqual({ queries: ["a1"], ignored: 1 })
  })

  it("skips brackets too long to be a card name, or spanning lines or nested brackets", () => {
    expect(parseCardQueries(`[[${"あ".repeat(61)}]] [[${"あ".repeat(60)}]]`).queries).toEqual([
      "あ".repeat(60),
    ])
    expect(parseCardQueries("[[line\nbreak]] [[a[b]c]]").queries).toEqual([])
    expect(parseCardQueries("[[長い名前]]", { maxLength: 3 }).queries).toEqual([])
  })
})
