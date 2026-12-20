import { describe, expect, it } from "vitest"

import { conditionClass } from "../condition-colors"
import { excludedAfter, filterSummary } from "./filters"

const options = ["a", "a-", "b", "c"].map((id) => ({ id, label: id.toUpperCase() }))

describe("filterSummary", () => {
  it("says all, none, a run of three or more as a range, and anything else as a list", () => {
    expect(filterSummary(options, new Set(["a", "a-", "b", "c"]))).toEqual({ kind: "all" })
    expect(filterSummary(options, new Set())).toEqual({ kind: "none" })
    expect(filterSummary(options, new Set(["a", "a-", "b"]))).toEqual({
      kind: "range",
      from: "A",
      to: "B",
    })
    expect(filterSummary(options, new Set(["a", "a-"]))).toEqual({
      kind: "list",
      labels: ["A", "A-"],
    })
    expect(filterSummary(options, new Set(["a", "b", "c"]))).toEqual({
      kind: "list",
      labels: ["A", "B", "C"],
    })
  })
})

describe("excludedAfter", () => {
  it("rewrites the exclusions of the listed ids and keeps the others", () => {
    expect(excludedAfter(["gone", "a"], ["a", "b", "c"], new Set(["a"]))).toEqual([
      "gone",
      "b",
      "c",
    ])
  })
})

describe("conditionClass", () => {
  it("colours each grade, every graded copy alike, and anything else as unknown", () => {
    expect(conditionClass("graded:psa:10")).toBe(conditionClass("graded:bgs:9"))
    expect(conditionClass("graded:psa:10")).not.toBe(conditionClass("unknown"))
    expect(conditionClass("unknown")).not.toBe(conditionClass("a-"))
    expect(conditionClass("toString")).toBe(conditionClass("unknown"))
  })
})
