import { describe, expect, it, vi } from "vitest"

import {
  finishGroups,
  finishKey,
  finishReference,
  finishScores,
  FinishSmoother,
  pickFinish,
} from "./finish"
import { warpQuad } from "./geometry"
import { parseScanCards } from "./search"
import type { Quad } from "./tensor"

const W = 120
const H = 168
type Rgb = readonly [number, number, number]

const GREEN: Rgb = [40, 150, 70]
const PINK: Rgb = [200, 80, 190]
const GEMS: readonly Rgb[] = [
  [230, 60, 60],
  [240, 200, 40],
]

/** A card with asymmetric art, a name bar and two corner gems. */
function card(
  bar: Rgb,
  gems: readonly Rgb[] = [GREEN, GREEN],
  light: Rgb = [1, 1, 1],
): Uint8ClampedArray {
  const pixels = new Uint8ClampedArray(W * H * 4)
  for (let y = 0; y < H; y += 1)
    for (let x = 0; x < W; x += 1) {
      const fx = x / W
      const fy = y / H
      let rgb: Rgb = [120, 120, 120]
      if (fy < 0.67) {
        if ((x - 35) ** 2 + (y - 48) ** 2 < 22 ** 2) rgb = [220, 220, 220]
        if (x > 56 && x < 90 && y > 23 && y < 45) rgb = [35, 35, 35]
        if (y > 0.7 * x + 18 && y < 0.7 * x + 26) rgb = [175, 175, 175]
      }
      if (fy >= 0.82 && fy < 0.93) {
        if (fx < 0.16) rgb = gems[0] ?? GREEN
        else if (fx >= 0.84) rgb = gems[1] ?? GREEN
        else if (fx >= 0.2 && fx < 0.8 && fy < 0.88) rgb = bar
      }
      const i = 4 * (y * W + x)
      pixels[i] = rgb[0] * light[0]
      pixels[i + 1] = rgb[1] * light[1]
      pixels[i + 2] = rgb[2] * light[2]
      pixels[i + 3] = 255
    }
  return pixels
}

function turned(pixels: Uint8ClampedArray): Uint8ClampedArray {
  const out = new Uint8ClampedArray(pixels.length)
  const n = W * H
  for (let i = 0; i < n; i += 1) out.set(pixels.subarray(4 * i, 4 * i + 4), 4 * (n - 1 - i))
  return out
}

const plainImage = card(GREEN)
const slImage = card(PINK, GEMS)
const references = [finishReference(plainImage), finishReference(slImage)]
const photo = (data: Uint8ClampedArray) => ({ data, width: W, height: H })
const fullQuad: Quad = [
  [0, 0],
  [W, 0],
  [W, H],
  [0, H],
]
const beforeName: Quad = [
  [0, -35],
  [W, -35],
  [W, H - 35],
  [0, H - 35],
]

const [plain, sl, other] = parseScanCards(
  [
    { no: "BP01-001", c: "c1", n: 1, f: 0, nm: "a", a: "x", k: "elf" },
    { no: "BP01-SL01", c: "c1", n: 2, f: 0, nm: "a", a: "x", k: "elf" },
    { no: "BP01-002", c: "c2", n: 3, f: 0, nm: "b", a: "y", k: "elf" },
  ],
  3,
)
if (!plain || !sl || !other) throw new Error("fixture cards")
const group = [plain, sl]

describe("printing frame check", () => {
  it("picks the SL printing for an SL card, even under a warm light", () => {
    const scores = finishScores(references, photo(card(PINK, GEMS, [1.2, 1, 0.8])))
    expect(scores).not.toBeNull()
    expect(pickFinish(group, scores?.scores ?? [], plain)).toBe(sl)
  })

  it.each([false, true])(
    "recovers a shifted and smaller card (upside down = %s)",
    async (upsideDown) => {
      // Off centre, so the upside-down search must normalise by the mirrored window.
      const x = 9
      const y = 6
      const scale = 0.91
      const left = -x / scale
      const top = -y / scale
      const right = (W - x) / scale
      const bottom = (H - y) / scale
      const crop = warpQuad(
        photo(slImage),
        [
          [left, top],
          [right, top],
          [right, bottom],
          [left, bottom],
        ],
        W,
        H,
      )
      const pixels = photo(upsideDown ? turned(crop) : crop)
      const validate = vi.spyOn(WebAssembly, "validate")
      vi.resetModules()
      try {
        const simd = (await import("./finish")).finishScores(references, pixels)
        expect(validate).toHaveReturnedWith(true)
        validate.mockReturnValue(false)
        vi.resetModules()
        const js = (await import("./finish")).finishScores(references, pixels)
        if (!simd || !js) throw new Error("expected distinct printing frames")
        // The kernel keeps JavaScript's operation order and rounding, so results are identical.
        expect(simd).toEqual(js)

        expect(pickFinish(group, simd.scores, plain)).toBe(sl)
        expect(simd.alignments).toHaveLength(2)
        for (const alignment of simd.alignments) {
          expect(alignment.turned).toBe(upsideDown)
          expect(Math.abs(alignment.x - x)).toBeLessThan(3)
          expect(Math.abs(alignment.y - y)).toBeLessThan(3)
          expect(Math.abs(alignment.scale - scale)).toBeLessThan(0.04)
        }
      } finally {
        validate.mockRestore()
      }
    },
  )

  it("keeps the plain printing for a plain card", () => {
    const result = finishScores(references, photo(card(GREEN, [GREEN, GREEN], [0.9, 1, 1.1])))
    expect(pickFinish(group, result?.scores ?? [], plain)).toBe(plain)
  })

  it.each([false, true])(
    "reads a missing name bar from the original photo (upside down = %s)",
    (upsideDown) => {
      const pixels = photo(slImage)
      const quad: Quad = upsideDown
        ? [beforeName[2], beforeName[3], beforeName[0], beforeName[1]]
        : beforeName
      const crop = photo(warpQuad(pixels, quad, W, H))
      const previous = finishScores(references, crop)
      if (!previous) throw new Error("expected distinct printing frames")
      expect(pickFinish(group, previous.scores, plain)).toBe(plain)

      const result = finishScores(references, crop, previous.alignments, { pixels, quad })
      expect(result?.alignments).toBe(previous.alignments)
      expect(pickFinish(group, result?.scores ?? [], plain)).toBe(sl)
    },
  )

  it("keeps the same scores when the compared regions are inside the crop", () => {
    const crop = photo(slImage)
    const previous = finishScores(references, crop)
    if (!previous) throw new Error("expected distinct printing frames")
    expect(
      finishScores(references, crop, previous.alignments, { pixels: crop, quad: fullQuad }),
    ).toEqual(previous)
  })

  it("compares the name bar when most corner pixels are also outside the photo", () => {
    const height = 144
    const pixels = { data: slImage.slice(0, W * height * 4), width: W, height }
    const crop = photo(warpQuad(pixels, beforeName, W, H))
    const result = finishScores(references, crop, undefined, { pixels, quad: beforeName })

    const nameReferences = [finishReference(plainImage), finishReference(card(PINK))]
    const nameOnly = finishScores(nameReferences, crop, result?.alignments, {
      pixels,
      quad: beforeName,
    })
    expect(pickFinish(group, result?.scores ?? [], plain)).toBe(sl)
    expect(result).not.toBeNull()
    expect(nameOnly).not.toBeNull()
    const plainScore = result?.scores[0]
    expect(plainScore).toEqual(nameOnly?.scores[0])
  })

  it("scores the current frame with the previous alignment", () => {
    const previous = finishScores(references, photo(plainImage))
    const current = finishScores(references, photo(slImage), previous?.alignments)
    expect(previous).not.toBeNull()
    expect(current?.alignments).toBe(previous?.alignments)
    expect(pickFinish(group, current?.scores ?? [], plain)).toBe(sl)
  })

  it("has nothing to compare when the printings share one frame (premium printings)", () => {
    const same = [finishReference(plainImage), finishReference(plainImage)]
    expect(finishScores(same, photo(slImage))).toBeNull()
  })

  it("keeps the plain printing unless another one leads by 10 degrees", () => {
    expect(pickFinish(group, [20, 20 - 10 + 0.1], plain)).toBe(plain)
    expect(pickFinish(group, [20, 20 - 10], plain)).toBe(sl)
    expect(pickFinish(group, [20, 5], other)).toBe(other)
  })

  it("groups the printings of one card, art and face only", () => {
    const groups = finishGroups([plain, sl, other])
    expect([...groups.keys()]).toEqual([finishKey(plain)])
    expect(groups.get(finishKey(plain))).toEqual([plain, sl])
  })

  it("does not let one odd frame flip the live answer", () => {
    const smoother = new FinishSmoother()
    expect(pickFinish(group, smoother.update("k", [5, 40]), plain)).toBe(plain)
    expect(pickFinish(group, smoother.update("k", [40, 5]), plain)).toBe(plain)
    smoother.update("k", [40, 5])
    smoother.update("k", [40, 5])
    expect(pickFinish(group, smoother.update("k", [40, 5]), plain)).toBe(sl)
    expect(pickFinish(group, smoother.update("other", [5, 40]), plain)).toBe(plain)
  })

  it("starts over after another card led, even one that could not be scored", () => {
    const smoother = new FinishSmoother()
    for (let i = 0; i < 6; i += 1) smoother.update("a", [40, 5])
    smoother.follow("b") // a card with a single printing: nothing to score
    expect(pickFinish(group, smoother.update("a", [5, 40]), plain)).toBe(plain)
  })
})
