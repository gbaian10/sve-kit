// Emojis the bot draws itself: the condition badges of a price preview. Each is a rounded
// square in a colour that runs from green (best) to red (worst), with the grade in white.
// The letters are strokes, not text, so the image does not depend on the fonts of the machine
// that uploads it.

/** The condition badges of a price preview, best first, then "not known" and "graded". */
type ConditionBadge = "a" | "a_minus" | "b" | "c" | "d" | "unknown" | "graded"
const CONDITION_BADGES: Readonly<Record<string, ConditionBadge>> = {
  a: "a",
  "a-": "a_minus",
  b: "b",
  c: "c",
  d: "d",
}

function conditionBadgeEmoji(badge: ConditionBadge): string {
  return `cond_${badge}`
}

/** The badge for a price offer's condition group (`a`, `a-`, …, `graded:psa:10`, `unknown`). */
export function conditionEmoji(group: string): string {
  if (group.startsWith("graded:")) return conditionBadgeEmoji("graded")
  return conditionBadgeEmoji(
    Object.hasOwn(CONDITION_BADGES, group) ? (CONDITION_BADGES[group] ?? "unknown") : "unknown",
  )
}

const SIZE = 128
const STROKE = 13

interface Badge {
  readonly color: string
  /** SVG path data for the white strokes, on the 128×128 canvas. */
  readonly strokes: string
  /** Shapes filled white instead, such as a star. */
  readonly filled?: string
}

const LETTER_A = "M38 98 L64 30 L90 98 M48 74 H80"
const BADGES: Record<ConditionBadge, Badge> = {
  a: { color: "#2f9e4f", strokes: LETTER_A },
  a_minus: {
    color: "#7fb02a",
    // The same letter moved left, and a minus sign after it.
    strokes: "M24 98 L47 30 L70 98 M33 74 H61 M84 66 H106",
  },
  b: {
    color: "#d39a00",
    strokes: "M44 30 V98 M44 30 H66 A17 17 0 0 1 66 64 H44 M66 64 A17 17 0 0 1 66 98 H44",
  },
  c: { color: "#e2761b", strokes: "M90 46 A31 35 0 1 0 90 82" },
  d: { color: "#d63d3d", strokes: "M44 30 V98 H58 A34 34 0 0 0 58 30 H44" },
  unknown: {
    color: "#767c85",
    strokes: "M46 48 A18 18 0 1 1 73 63 Q64 69 64 80 M64 100 V101",
  },
  graded: {
    color: "#7a5bd6",
    strokes: "",
    filled:
      "M64 24 L75.2 50.6 L104 53 L82.1 71.9 L88.7 100 L64 85 L39.3 100 L45.9 71.9 L24 53 L52.8 50.6 Z",
  },
}

function draw(badge: Badge): string {
  const size = String(SIZE)
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">` +
    `<rect x="6" y="6" width="116" height="116" rx="26" fill="${badge.color}"/>` +
    (badge.strokes === ""
      ? ""
      : `<path d="${badge.strokes}" fill="none" stroke="#fff" stroke-width="${String(STROKE)}" stroke-linecap="round" stroke-linejoin="round"/>`) +
    (badge.filled === undefined ? "" : `<path d="${badge.filled}" fill="#fff"/>`) +
    `</svg>`
  )
}

/** Base name → the SVG of every emoji drawn here. */
export const DRAWN_EMOJIS: ReadonlyMap<string, string> = new Map(
  (Object.keys(BADGES) as ConditionBadge[]).map((badge) => [
    conditionBadgeEmoji(badge),
    draw(BADGES[badge]),
  ]),
)
