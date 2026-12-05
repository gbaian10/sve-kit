import { markerPieces } from "../../../web/src/domain/textMarkers"
import { type EmojiTable, markerEmoji, NO_EMOJI } from "./emoji"

// Card text for a Discord message. Markers (`{進化}`, `{コスト1}`, `{icon_evolve|[Evolve]}`) are
// icons on the site; here they become the same icons as emojis where one is uploaded, and
// otherwise the text they stand for. The site's module parses them.

const INLINE = /[\\*_~`|]/gu
// Characters that only mean something at the start of a line: headings, quotes, lists.
const LINE_START = /^(\s*)([#>-]|\d+\.)/gmu

/** Text shown literally by Discord's markdown. */
export function escapeMarkdown(text: string): string {
  return text.replace(INLINE, "\\$&").replace(LINE_START, "$1\\$2")
}

// Brackets start a link, a mention or an emoji. One pass with the backslash, so that nothing
// escaped here is escaped a second time.
const INLINE_AND_LINKS = /[\\*_~`|\[\]<>]/gu

/** Like `escapeMarkdown`, for text from outside the card data, where a link must not start. */
export function escapeLabel(text: string): string {
  return text.replace(INLINE_AND_LINKS, "\\$&").replace(LINE_START, "$1\\$2")
}

/** Card text with every recognized marker replaced by its emoji or a bracketed label. */
export function cardTextToMarkdown(text: string, emoji: EmojiTable = NO_EMOJI): string {
  return markerPieces(text)
    .map((piece) => {
      if (piece.kind === "text") return escapeMarkdown(piece.text)
      const base = markerEmoji(piece.marker)
      const icon = base === undefined ? undefined : emoji.get(base)
      if (icon !== undefined) return icon
      // EN alts already carry square brackets and 《…》 markers their own; the rest get the
      // lenticular brackets card text uses for keywords.
      const bracketed = /^(?:\[.*\]|《.*》)$/u.test(piece.alt)
      return escapeMarkdown(bracketed ? piece.alt : `【${piece.alt}】`)
    })
    .join("")
}

/**
 * Cuts text to `limit` UTF-16 units without splitting a code point or an emoji reference
 * (`<:name:id>`, which would show as its source text), marking the cut.
 */
export function truncate(text: string, limit: number): string {
  if (text.length <= limit) return text
  let kept = ""
  for (const char of text) {
    if (kept.length + char.length > limit - 1) break
    kept += char
  }
  return `${kept.replace(/<a?:\w*(?::\d*)?$/u, "")}…`
}
