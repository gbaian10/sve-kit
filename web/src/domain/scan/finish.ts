import {
  alignedCrops,
  FINISH_HEIGHT,
  FINISH_WIDTH,
  type FinishAlignment,
  locatePrintings,
  normalizedArt,
} from "./finish-align"
import { type Pixels, quadPixelReader } from "./geometry"
import type { ScanCard } from "./search"
import type { Quad } from "./tensor"

export { FINISH_HEIGHT, FINISH_WIDTH, type FinishAlignment } from "./finish-align"

/** Frame regions as fractions of the card (x0, y0, x1, y1): cost and gem corners, then the name bar. */
const REGIONS: readonly (readonly [number, number, number, number])[] = [
  [0.02, 0.82, 0.16, 0.93],
  [0.84, 0.82, 0.98, 0.93],
  [0.2, 0.82, 0.35, 0.88],
  [0.35, 0.82, 0.5, 0.88],
  [0.5, 0.82, 0.65, 0.88],
  [0.65, 0.82, 0.8, 0.88],
]
const FRAME_REGIONS = REGIONS.map(([x0, y0, x1, y1]) => ({
  left: Math.floor(x0 * FINISH_WIDTH),
  top: Math.floor(y0 * FINISH_HEIGHT),
  right: Math.floor(x1 * FINISH_WIDTH),
  bottom: Math.floor(y1 * FINISH_HEIGHT),
}))
const FIRST_NAME_REGION = 2
/** Degrees: a region counts only where two printings' hues differ more than this. */
const FINISH_SPLIT = 25
/** Degrees: another printing replaces the plain one only when it matches this much better. */
const FINISH_MARGIN = 10
/** Weight of the newest frame in the running score of the live camera. */
const FINISH_EMA = 0.3

/** The (a, b) chroma of each frame region, in CIE Lab. */
type Finish = readonly (readonly [number, number])[]

function linear(v: number): number {
  const c = Math.min(255, v) / 255
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
}

function labF(t: number): number {
  return t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116
}

function whiteBalance(rgba: Uint8ClampedArray) {
  const n = FINISH_WIDTH * FINISH_HEIGHT
  let r = 0
  let g = 0
  let b = 0
  for (let i = 0; i < n; i += 1) {
    r += rgba[4 * i] ?? 0
    g += rgba[4 * i + 1] ?? 0
    b += rgba[4 * i + 2] ?? 0
  }
  // Gray world: scale each channel so the card's average is neutral.
  const all = (r + g + b) / 3
  return [all / (r + n), all / (g + n), all / (b + n)] as const
}

function regionChroma(
  rgba: Uint8ClampedArray,
  { left, top, right, bottom }: (typeof FRAME_REGIONS)[number],
  gain: ReturnType<typeof whiteBalance>,
  skipMissing: boolean,
) {
  let a = 0
  let bb = 0
  let k = 0
  for (let y = top; y < bottom; y += 1)
    for (let x = left; x < right; x += 1) {
      const i = 4 * (y * FINISH_WIDTH + x)
      if (skipMissing && rgba[i + 3] === 0) continue
      const lr = linear((rgba[i] ?? 0) * gain[0])
      const lg = linear((rgba[i + 1] ?? 0) * gain[1])
      const lb = linear((rgba[i + 2] ?? 0) * gain[2])
      const fx = labF((0.4124 * lr + 0.3576 * lg + 0.1805 * lb) / 0.9505)
      const fy = labF(0.2126 * lr + 0.7152 * lg + 0.0722 * lb)
      const fz = labF((0.0193 * lr + 0.1192 * lg + 0.9505 * lb) / 1.089)
      a += 500 * (fx - fy)
      bb += 200 * (fy - fz)
      k += 1
    }
  return {
    hue: [a / Math.max(k, 1), bb / Math.max(k, 1)] as const,
    enoughPixels: k * 2 >= (right - left) * (bottom - top),
  }
}

function outside(value: number, size: number): boolean {
  return value < 0 || value > size - 1
}

function regionOutside(
  { left, top, right, bottom }: (typeof FRAME_REGIONS)[number],
  { scale, x, y }: FinishAlignment,
): boolean {
  return (
    outside(x + left * scale, FINISH_WIDTH) ||
    outside(x + (right - 1) * scale, FINISH_WIDTH) ||
    outside(y + top * scale, FINISH_HEIGHT) ||
    outside(y + (bottom - 1) * scale, FINISH_HEIGHT)
  )
}

function fillOutside(
  crop: Uint8ClampedArray,
  { left, top, right, bottom }: (typeof FRAME_REGIONS)[number],
  { scale, x, y, turned }: FinishAlignment,
  read: ReturnType<typeof quadPixelReader>,
): void {
  for (let row = top; row < bottom; row += 1) {
    const v = y + row * scale
    for (let col = left; col < right; col += 1) {
      const u = x + col * scale
      if (outside(u, FINISH_WIDTH) || outside(v, FINISH_HEIGHT)) {
        // The half-pixel offset converts pixel centres to the quadrilateral's edge coordinates.
        read(
          turned ? FINISH_WIDTH - u - 0.5 : u + 0.5,
          turned ? FINISH_HEIGHT - v - 0.5 : v + 0.5,
          crop,
          4 * (row * FINISH_WIDTH + col),
        )
      }
    }
  }
}

/** Angle between two chroma vectors in degrees: the hue difference. */
function hueGap(p: readonly [number, number], q: readonly [number, number]): number {
  const cos = (p[0] * q[0] + p[1] * q[1]) / Math.max(Math.hypot(...p) * Math.hypot(...q), 1e-6)
  return (Math.acos(Math.max(-1, Math.min(1, cos))) * 180) / Math.PI
}

/** Printings of the same card, art and face: the ones the recogniser cannot tell apart. */
export function finishKey(card: ScanCard): string {
  return `${card.cardId}|${card.artGroup}|${String(card.face)}`
}

/** Groups with more than one printing, by `finishKey`. */
export function finishGroups(cards: readonly ScanCard[]): Map<string, ScanCard[]> {
  const groups = new Map<string, ScanCard[]>()
  for (const card of cards) {
    const key = finishKey(card)
    const group = groups.get(key)
    if (group) group.push(card)
    else groups.set(key, [card])
  }
  for (const [key, group] of groups) if (group.length < 2) groups.delete(key)
  return groups
}

export interface FinishReference {
  readonly finish: Finish
  readonly art: Float32Array
}

/** An official image at the finish check's resolution. */
export function finishReference(data: Uint8ClampedArray): FinishReference {
  const gain = whiteBalance(data)
  return {
    finish: FRAME_REGIONS.map((region) => regionChroma(data, region, gain, false).hue),
    art: normalizedArt({ data, width: FINISH_WIDTH, height: FINISH_HEIGHT }),
  }
}

/** Mean hue gap to each printing, reusing transforms from the same group if supplied. */
export function finishScores(
  references: readonly FinishReference[],
  photo: Pixels,
  previous?: readonly FinishAlignment[],
  source?: { readonly pixels: Pixels; readonly quad: Quad },
): { scores: number[]; alignments: readonly FinishAlignment[] } | null {
  const first = references[0]
  if (!first) return null
  const used = first.finish.map((hue, region) =>
    references.some(({ finish }) => {
      const other = finish[region]
      return other !== undefined && hueGap(other, hue) > FINISH_SPLIT
    }),
  )
  if (!used.some(Boolean)) return null
  const alignments =
    previous ??
    locatePrintings(
      photo,
      references.map(({ art }) => art),
    )
  const nameOutside =
    source &&
    alignments.some((alignment) =>
      FRAME_REGIONS.some(
        (region, index) =>
          index >= FIRST_NAME_REGION && used[index] && regionOutside(region, alignment),
      ),
    )
  const read = nameOutside
    ? quadPixelReader(source.pixels, source.quad, FINISH_WIDTH, FINISH_HEIGHT)
    : undefined
  const crops = alignedCrops(photo, alignments)
  const measured = crops.map((crop, index) => {
    // Keep the crop's white balance when sampling the frame from the photo.
    const gain = whiteBalance(crop)
    const alignment = alignments[index]
    return FRAME_REGIONS.map((region, at) => {
      if (!used[at]) return null
      if (read && alignment && regionOutside(region, alignment))
        fillOutside(crop, region, alignment, read)
      const measured = regionChroma(crop, region, gain, read !== undefined)
      return measured.enoughPixels ? measured.hue : null
    })
  })
  // Each printing needs to be scored on the same regions.
  const comparable = used.map(
    (on, region) => on && measured.every((finish) => finish[region] !== null),
  )
  if (!comparable.some(Boolean)) return null
  const scores = measured.map((finish, index) => {
    const ref = references[index]?.finish
    let sum = 0
    let count = 0
    comparable.forEach((on, region) => {
      const p = finish[region]
      const q = ref?.[region]
      if (on && p && q) {
        sum += hueGap(p, q)
        count += 1
      }
    })
    return sum / Math.max(count, 1)
  })
  return { scores, alignments }
}

/**
 * The printing to show: the best-matching one when it beats `plain` by `FINISH_MARGIN`,
 * otherwise `plain`. `scores` follow `group`.
 */
export function pickFinish(
  group: readonly ScanCard[],
  scores: readonly number[],
  plain: ScanCard,
): ScanCard {
  const plainAt = group.indexOf(plain)
  const plainScore = scores[plainAt]
  if (plainAt < 0 || plainScore === undefined) return plain
  let best = plainAt
  scores.forEach((score, at) => {
    if (score < (scores[best] ?? Infinity)) best = at
  })
  const bestScore = scores[best]
  return bestScore !== undefined && plainScore - bestScore >= FINISH_MARGIN
    ? (group[best] ?? plain)
    : plain
}

/** The live camera's running scores: one frame of glare does not flip the printing. */
export class FinishSmoother {
  private key = ""
  private scores: number[] = []

  /** Starts over when the leading card changes, also on frames that cannot be scored. */
  follow(key: string): void {
    if (key === this.key) return
    this.key = key
    this.scores = []
  }

  /** Folds this frame's scores in; a different group starts over. */
  update(key: string, scores: readonly number[]): number[] {
    this.follow(key)
    if (scores.length !== this.scores.length) this.scores = [...scores]
    else
      this.scores = this.scores.map(
        (old, at) => (1 - FINISH_EMA) * old + FINISH_EMA * (scores[at] ?? old),
      )
    return this.scores
  }

  reset(): void {
    this.key = ""
    this.scores = []
  }
}
