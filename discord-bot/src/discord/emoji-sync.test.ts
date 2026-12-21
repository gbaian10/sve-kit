import { existsSync } from "node:fs"
import { readFile } from "node:fs/promises"
import path from "node:path"

import { createCanvas, loadImage } from "@napi-rs/canvas"
import { describe, expect, it } from "bun:test"

import { DRAWN_EMOJIS } from "../price/badges"
import { emojiTable } from "../reply/emoji"
import {
  EMOJI_COUNT,
  EMOJI_FILES,
  type EmojiApi,
  findAssets,
  nameFor,
  type OwnedEmoji,
  planEmojiSync,
  renderEmoji,
  syncEmojis,
} from "./emoji-sync"

const assets = findAssets()

describe("emoji images", () => {
  it("come from the site's assets, one file per emoji", () => {
    expect(EMOJI_FILES.size).toBe(37)
    for (const file of EMOJI_FILES.values()) expect(existsSync(path.join(assets, file))).toBe(true)
    expect(EMOJI_FILES.get("cost_3")).toBe("card-labels/cost/cost-03.svg")
    expect(EMOJI_FILES.get("class_sword")).toBe("official/class/sword.svg")
  })

  it("are drawn by the bot where the site has none: the condition badges", async () => {
    expect([...DRAWN_EMOJIS.keys()]).toEqual([
      "cond_a",
      "cond_a_minus",
      "cond_b",
      "cond_c",
      "cond_d",
      "cond_unknown",
      "cond_graded",
    ])
    expect(EMOJI_COUNT).toBe(44)
    // Each its own colour, and no text: a font would differ between machines.
    const colors = [...DRAWN_EMOJIS.values()].map(
      (svg) => /<rect[^>]* fill="(#\w+)"/u.exec(svg)?.[1],
    )
    expect(new Set(colors).size).toBe(7)
    for (const svg of DRAWN_EMOJIS.values()) {
      expect(svg).not.toContain("<text")
      const png = await renderEmoji(Buffer.from(svg))
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([128, 128])
    }
  })

  it("are drawn as 128×128 PNG from a small PNG and from an SVG", async () => {
    for (const base of ["evolve", "cost_x"]) {
      const file = EMOJI_FILES.get(base) ?? ""
      const png = await renderEmoji(await readFile(path.join(assets, file)))
      expect(png.subarray(1, 4).toString("latin1")).toBe("PNG")
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([128, 128])
      expect(png.length).toBeLessThan(256 * 1024)
    }
  })

  it("keep their proportions: a wide image is centred, with nothing above or below it", async () => {
    const wide =
      '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20">' +
      '<rect width="40" height="20" fill="#ff0000"/></svg>'
    const image = await loadImage(await renderEmoji(Buffer.from(wide)))
    const canvas = createCanvas(128, 128)
    const context = canvas.getContext("2d")
    context.drawImage(image, 0, 0)
    const at = (x: number, y: number) => [...context.getImageData(x, y, 1, 1).data]
    // 128 wide and 64 tall, from row 32 to row 95.
    expect(at(64, 16)).toEqual([0, 0, 0, 0])
    expect(at(64, 112)).toEqual([0, 0, 0, 0])
    for (const [x, y] of [
      [2, 34],
      [64, 64],
      [125, 93],
    ] as const)
      expect(at(x, y)).toEqual([255, 0, 0, 255])
  })

  it("get a name that changes with the image and nothing else", () => {
    const a = new Uint8Array([1, 2, 3])
    expect(nameFor("evolve", a)).toBe(nameFor("evolve", new Uint8Array([1, 2, 3])))
    expect(nameFor("evolve", a)).not.toBe(nameFor("evolve", new Uint8Array([1, 2, 4])))
    expect(nameFor("evolve", a)).toMatch(/^sve_evolve_[0-9a-f]{8}$/u)
  })
})

describe("emoji sync", () => {
  it("uploads what is missing, deletes its own outdated ones and leaves the rest", () => {
    const owned: OwnedEmoji[] = [
      { id: "1", name: "sve_evolve_aaaaaaaa" },
      { id: "2", name: "sve_hp_00000000" },
      { id: "3", name: "not_ours" },
    ]
    expect(planEmojiSync(owned, ["sve_evolve_aaaaaaaa", "sve_hp_bbbbbbbb"])).toEqual({
      create: ["sve_hp_bbbbbbbb"],
      remove: [{ id: "2", name: "sve_hp_00000000" }],
    })
  })

  it("uploads everything once, and nothing when run again", async () => {
    const owned: OwnedEmoji[] = [{ id: "900", name: "sve_evolve_00000000" }]
    const uploads: string[] = []
    const api: EmojiApi = {
      list: () => Promise.resolve([...owned]),
      create: (name, image) => {
        uploads.push(image.slice(0, 22))
        owned.push({ id: String(owned.length), name })
        return Promise.resolve()
      },
      remove: (id) => {
        owned.splice(
          owned.findIndex((emoji) => emoji.id === id),
          1,
        )
        return Promise.resolve()
      },
    }
    expect(await syncEmojis(api, assets)).toEqual({ created: 44, removed: 1, kept: 0 })
    expect(new Set(uploads)).toEqual(new Set(["data:image/png;base64,"]))
    expect(await syncEmojis(api, assets)).toEqual({ created: 0, removed: 0, kept: 44 })
    // What the running bot reads back covers every emoji it can ask for.
    expect([...emojiTable(owned).keys()].sort()).toEqual(
      [...EMOJI_FILES.keys(), ...DRAWN_EMOJIS.keys()].sort(),
    )
  })
})
