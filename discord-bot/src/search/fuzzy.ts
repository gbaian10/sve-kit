import { normalizeText } from "../../../web/src/domain/normalize"

// Typo tolerance for names nothing else matched (layer 4 of the look-up). Partial input is already
// handled by prefix/contains matching, so what is left is "a few characters are wrong", which
// edit distance measures directly; bigram similarity ranks short names wrongly.

/** Search-normalized text with hiragana read as katakana, so `ごぶりん` finds `ゴブリン`. */
export function foldName(text: string): string {
  return normalizeText(text).replaceAll(/[ぁ-ゖ]/gu, (kana) =>
    String.fromCodePoint((kana.codePointAt(0) ?? 0) + 0x60),
  )
}

/**
 * Optimal string alignment distance (an adjacent swap costs 1) over code points. Returns
 * `max + 1` as soon as the distance is known to exceed `max`.
 */
export function editDistance(a: readonly string[], b: readonly string[], max: number): number {
  if (Math.abs(a.length - b.length) > max) return max + 1
  let beforePrevious: number[] = []
  let previous = Array.from({ length: b.length + 1 }, (_, column) => column)
  for (let i = 1; i <= a.length; i += 1) {
    const row = [i]
    let best = i
    for (let j = 1; j <= b.length; j += 1) {
      const substitution = (previous[j - 1] ?? 0) + (a[i - 1] === b[j - 1] ? 0 : 1)
      let value = Math.min((previous[j] ?? 0) + 1, (row[j - 1] ?? 0) + 1, substitution)
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1])
        value = Math.min(value, (beforePrevious[j - 2] ?? 0) + 1)
      row.push(value)
      if (value < best) best = value
    }
    if (best > max) return max + 1
    beforePrevious = previous
    previous = row
  }
  return previous[b.length] ?? max + 1
}

/**
 * What stands between the parts of a name: the dot between a title and the character it
 * belongs to (稱號‧名字, 称号・名前), the comma and the spaces of an English name, brackets.
 */
const PART_BREAKS = /[‧・·•,、:「」『』()]+/u
const WORD_BREAKS = /[\s‧・·•,、:「」『』()]+/u
/** Nothing shorter is offered as a guess: with one character wrong, too little of it is left. */
const MIN_PART_LENGTH = 3

/**
 * The parts of a name a player may type on its own, folded: people remember the character
 * (嘉魯蜜兒, Galmieux), seldom the title before it, and many cards share one character. Both
 * the phrases between punctuation and their single words, without the whole name itself.
 */
export function nameParts(text: string): string[][] {
  const plain = text.normalize("NFKC")
  const whole = foldName(text)
  const parts = new Set(
    [...plain.split(PART_BREAKS), ...plain.split(WORD_BREAKS)].map((part) => foldName(part)),
  )
  parts.delete(whole)
  return [...parts].map((part) => Array.from(part)).filter((part) => part.length >= MIN_PART_LENGTH)
}

/**
 * The shortest input a wrong character is tolerated in, by what it is written with. Measured on
 * the card names: one wrong character in three kanji brings in hardly any other card; three
 * kana are one apart from many names (アリサ, アリア, アリス), and so are English words of
 * three or four letters (gold, good; mate, male).
 */
function shortestGuess(query: readonly string[]): number {
  const text = query.join("")
  if (/\p{Script=Han}/u.test(text)) return MIN_PART_LENGTH
  return /[\p{Script=Katakana}\p{Script=Hiragana}]/u.test(text) ? 4 : 5
}

/** Wrong characters tolerated for this input; 0 means "do not guess". */
export function allowedErrors(query: readonly string[]): number {
  const length = query.length
  if (length < shortestGuess(query)) return 0
  if (length <= 7) return 1
  if (length <= 12) return 2
  return 3
}

/**
 * How alike a folded input and a folded name or part of a name are (1 = identical), or null
 * when they are too far apart to offer as a guess.
 */
export function nameSimilarity(
  query: readonly string[],
  name: readonly string[],
  allowed = allowedErrors(query),
): number | null {
  if (allowed === 0 || name.length < MIN_PART_LENGTH) return null
  const distance = editDistance(query, name, allowed)
  if (distance > allowed) return null
  return 1 - distance / Math.max(query.length, name.length)
}
