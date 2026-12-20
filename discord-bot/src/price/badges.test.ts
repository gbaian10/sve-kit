import { describe, expect, it } from "bun:test"

import { conditionEmoji } from "./badges"

describe("condition badges", () => {
  it("names the badge of a price offer's condition", () => {
    expect(["a", "a-", "b", "c", "d"].map(conditionEmoji)).toEqual([
      "cond_a",
      "cond_a_minus",
      "cond_b",
      "cond_c",
      "cond_d",
    ])
    expect(conditionEmoji("graded:psa:10")).toBe("cond_graded")
    // Whatever is not a known grade, a property of every object included.
    expect(["unknown", "s", "constructor"].map(conditionEmoji)).toEqual([
      "cond_unknown",
      "cond_unknown",
      "cond_unknown",
    ])
  })
})
