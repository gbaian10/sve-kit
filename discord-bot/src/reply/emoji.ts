import type { DesignClass } from "../../../web/src/domain/classes"
import type { TextMarker } from "../../../web/src/domain/textMarkers"

// Icons in a reply are application emojis: small images the app owns and may use anywhere.
// Each has a short base name here; the uploaded name adds a prefix and a content hash
// (`sve_evolve_1a2b3c4d`), so a changed image is a new emoji and the old one can be dropped.

export const EMOJI_PREFIX = "sve_"

/** Base name → the `<:name:id>` text that shows the emoji, when that emoji is uploaded. */
export interface EmojiTable {
  get(base: string): string | undefined
}

export const NO_EMOJI: EmojiTable = new Map()

// The official crystals stop at 10, as on the site; a higher cost stays as text.
const COST_MAX = 10
// Wide labels: an emoji is drawn in a square, where these would be too small to read.
const TEXT_ONLY: ReadonlySet<string> = new Set(["quick", "ub"])

/** The base name of the emoji that draws a card-text marker, when it has one. */
export function markerEmoji(marker: TextMarker): string | undefined {
  if (marker.kind === "cost") return costEmoji(marker.cost)
  return TEXT_ONLY.has(marker.id) ? undefined : marker.id
}

/** The cost crystal for a number; NaN is the X crystal. */
export function costEmoji(cost: number): string | undefined {
  if (Number.isNaN(cost)) return "cost_x"
  return Number.isInteger(cost) && cost >= 0 && cost <= COST_MAX
    ? `cost_${String(cost)}`
    : undefined
}

export function classEmoji(designClass: DesignClass): string {
  return `class_${designClass}`
}

export const ATTACK_EMOJI = "power"
export const DEFENSE_EMOJI = "hp"
export const EVOLVE_EMOJI = "evolve"

/** The uploaded name of an emoji: prefix, base name and the hash that identifies its image. */
export function emojiName(base: string, hash: string): string {
  return `${EMOJI_PREFIX}${base}_${hash}`
}

const NAME = /^sve_([a-z0-9_]+)_[0-9a-f]{8}$/u

/** The table for the emojis an application owns; names this bot did not upload are skipped. */
export function emojiTable(
  items: readonly { readonly id: string | null; readonly name: string | null }[],
): ReadonlyMap<string, string> {
  const table = new Map<string, string>()
  for (const { id, name } of items) {
    const base = name === null ? undefined : NAME.exec(name)?.[1]
    if (base !== undefined && id !== null) table.set(base, `<:${name ?? ""}:${id}>`)
  }
  return table
}

const REFERENCE = /^<:(\w+):(\d+)>$/u

/**
 * The emoji that a `<:name:id>` text shows, in the shape a button's `emoji` field takes: the
 * places that are not message text name an emoji by its id.
 */
export function emojiParts(reference: string): { id: string; name: string } | undefined {
  const [, name, id] = REFERENCE.exec(reference) ?? []
  return name === undefined || id === undefined ? undefined : { id, name }
}
