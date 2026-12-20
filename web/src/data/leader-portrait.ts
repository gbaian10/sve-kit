import { integerValue, type JsonObject, objectValue } from "./format-v3/json"

/** Fractions of the complete card image, independent of the chosen WebP size. */
export interface LeaderPortraitFrame {
  readonly left: number
  readonly top: number
  readonly width: number
  readonly height: number
}

const PPM = 1_000_000

function start(center: number, size: number): number {
  return Math.min(Math.max(center / PPM - size / 2, 0), 1 - size)
}

export function leaderPortraitFrame(
  manifest: JsonObject,
  printingId: string,
  faceId: string,
): LeaderPortraitFrame | undefined {
  const portraits = manifest["leader_portraits"]
  if (portraits === undefined) return undefined
  const printing = objectValue(portraits)[printingId]
  if (printing === undefined) return undefined
  const value = objectValue(printing)[faceId]
  if (value === undefined) return undefined
  const head = objectValue(value)
  const rx = integerValue(head["radius_x_ppm"])
  const ry = integerValue(head["radius_y_ppm"])
  // A square occupies different fractions of the two axes. Only shrink it if moving it cannot fit.
  const scale = Math.min(200 / integerValue(head["head_percent"]) / PPM, 1 / Math.max(rx, ry))
  const width = rx * scale
  const height = ry * scale
  return {
    left: start(integerValue(head["x_ppm"]), width),
    top: start(integerValue(head["y_ppm"]), height),
    width,
    height,
  }
}
