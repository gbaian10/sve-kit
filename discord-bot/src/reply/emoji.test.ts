import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"

import { describe, expect, it } from "bun:test"

import { CLASS_COLOR } from "./colors"
import { classEmoji, costEmoji, emojiName, emojiParts, emojiTable, markerEmoji } from "./emoji"

describe("emoji names", () => {
  it("names the emoji of a marker, a cost and a class", () => {
    expect(markerEmoji({ kind: "keyword", id: "fanfare" })).toBe("fanfare")
    expect(markerEmoji({ kind: "class", id: "royal" })).toBe("royal")
    expect(markerEmoji({ kind: "cost", cost: 0 })).toBe("cost_0")
    expect(markerEmoji({ kind: "cost", cost: 10 })).toBe("cost_10")
    expect(markerEmoji({ kind: "cost", cost: Number.NaN })).toBe("cost_x")
    expect(classEmoji("abyss")).toBe("class_abyss")
  })

  it("has none for a cost above 10 or for the wide Quick and UB labels", () => {
    expect(costEmoji(11)).toBeUndefined()
    expect(costEmoji(-1)).toBeUndefined()
    expect(markerEmoji({ kind: "keyword", id: "quick" })).toBeUndefined()
    expect(markerEmoji({ kind: "keyword", id: "ub" })).toBeUndefined()
  })

  it("reads the application's emojis into a table, skipping names it did not upload", () => {
    const table = emojiTable([
      { id: "11", name: emojiName("evolve", "0a1b2c3d") },
      { id: "12", name: emojiName("cost_10", "ffffffff") },
      { id: "13", name: "someone_elses" },
      { id: "14", name: "sve_evolve" },
      { id: null, name: emojiName("hp", "0a1b2c3d") },
      { id: "15", name: null },
    ])
    expect([...table]).toEqual([
      ["evolve", "<:sve_evolve_0a1b2c3d:11>"],
      ["cost_10", "<:sve_cost_10_ffffffff:12>"],
    ])
    // Discord allows 32 characters in an emoji name.
    expect(emojiName("class_neutral", "0a1b2c3d").length).toBeLessThanOrEqual(32)
  })

  it("names an emoji by id for a button, from the text that shows it", () => {
    expect(emojiParts("<:sve_evolve_0a1b2c3d:42>")).toEqual({
      id: "42",
      name: "sve_evolve_0a1b2c3d",
    })
    expect(emojiParts("evolve")).toBeUndefined()
  })
})

describe("class colours", () => {
  it("are the site's dark-theme class colours", () => {
    const tokens = readFileSync(
      fileURLToPath(new URL("../../../web/src/styles/tokens.css", import.meta.url)),
      "utf8",
    )
    for (const [name, color] of Object.entries(CLASS_COLOR))
      expect(tokens).toContain(`--${name}: #${color.toString(16).padStart(6, "0")};`)
  })
})
