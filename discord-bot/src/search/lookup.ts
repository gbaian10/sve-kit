import { normalizeText } from "../../../web/src/domain/normalize"
import type { Region, TextLang } from "../../../web/src/domain/search"
import { matchEntry, representativePrinting } from "../../../web/src/domain/search-match"
import { foldName, nameSimilarity } from "./fuzzy"
import { type CardName, type CardRecord, type CardRecords, REGIONS } from "./records"

// The query rules. Matching itself is web's `matchEntry`; this module only decides which
// layer answers and how many cards that is.

/**
 * 1 card number, 2 whole name, 3 partial (number prefix, name prefix or contains), 4 similar name.
 * A lower layer with any result hides the higher ones.
 */
export type Layer = 1 | 2 | 3 | 4

export interface Hit {
  readonly cardId: string
  readonly printingId: string
  readonly region: Region
  /** The language to answer in: that of the name typed, or the default for a card number. */
  readonly lang: TextLang
  /** The name the query matched or resembles; absent when a card number matched. */
  readonly matched?: string
}

export type LookupResult =
  /** One card. `certain` is false for layers 3 and 4: the reply says "maybe you meant". */
  | {
      readonly kind: "card"
      readonly query: string
      readonly layer: Layer
      readonly certain: boolean
      readonly hit: Hit
    }
  /** Several cards: all of them up to `LIST_ALL`, the first row of more (`total`). */
  | {
      readonly kind: "choices"
      readonly query: string
      readonly layer: Layer
      readonly hits: readonly Hit[]
      readonly total: number
    }
  | { readonly kind: "none"; readonly query: string }

export interface LookupOptions {
  /**
   * The reader's language: for hits that carry none of their own (a JP card number), and for a
   * name that reads the same in several languages.
   */
  readonly defaultLang?: TextLang
  /** How many of several cards to return, instead of the rule of `LIST_ALL` and one row. */
  readonly choiceLimit?: number
}

/**
 * Candidate buttons in one row. A box is about as wide as three short buttons, and Discord
 * wraps a row that does not fit into lines of one or two; card names are long, so two it is.
 * The one number to change: the rows of a list, and how many of a long one are offered,
 * follow from it.
 */
export const CHOICES_PER_ROW = 2
/** Up to this many matching cards are all offered, in as many rows as that takes. */
const LIST_ALL = 9
/** Of more than that only the first row is, and the reply asks for more characters. */
const LIST_FIRST = CHOICES_PER_ROW

interface Found {
  readonly record: CardRecord
  readonly rank: number
  /** Similarity for layer 4, so closer names come first. */
  readonly score: number
  readonly region?: Region
  readonly printingId?: string
  readonly name?: CardName
  /** The base card answering for an evolved card that matched, not a match of its own. */
  readonly standIn?: boolean
}

function nameHit(
  record: CardRecord,
  name: CardName | undefined,
  fallback: TextLang,
): Hit | undefined {
  const preferred: Region = name?.lang === "en" ? "en" : "jp"
  const region = record.entries[preferred] ? preferred : preferred === "jp" ? "en" : "jp"
  const entry = record.entries[region]
  const printingId = entry ? representativePrinting(entry, region) : undefined
  if (printingId === undefined) return undefined
  return {
    cardId: record.cardId,
    printingId,
    region,
    lang: name?.lang ?? (region === "en" ? "en" : fallback),
    ...(name ? { matched: name.text } : {}),
  }
}

/** Folds an evolved card into its base card and keeps the best member of each pair. */
function grouped(records: CardRecords, found: readonly Found[]): Found[] {
  const groups = new Map<string, Found>()
  for (const item of found) {
    const base = item.record.baseId ? records.byId.get(item.record.baseId) : undefined
    // The base card answers for the pair; a number that pointed at the evolved card is dropped.
    const own: Found = base
      ? {
          record: base,
          rank: item.rank,
          score: item.score,
          standIn: true,
          ...(item.name ? { name: item.name } : {}),
        }
      : item
    const known = groups.get(own.record.cardId)
    if (
      !known ||
      own.rank < known.rank ||
      (own.rank === known.rank &&
        (own.score > known.score ||
          (own.score === known.score && known.standIn === true && own.standIn !== true)))
    )
      groups.set(own.record.cardId, own)
  }
  return [...groups.values()]
}

/**
 * Card numbers in the order a reader counts them: runs of digits by value, the rest as printed,
 * so LD2 comes before LD10 and BP02 before BP10.
 */
export function compareCardNo(a: string, b: string): number {
  const runs = (cardNo: string) => cardNo.match(/\d+|\D+/gu) ?? []
  const left = runs(a)
  const right = runs(b)
  for (const [index, x] of left.entries()) {
    const y = right[index]
    if (y === undefined) return 1
    if (x === y) continue
    const order =
      /^\d/u.test(x) && /^\d/u.test(y) ? Number(x) - Number(y) : x < y ? -1 : x > y ? 1 : 0
    if (order !== 0) return order
  }
  return left.length < right.length ? -1 : a < b ? -1 : a > b ? 1 : 0
}

function settle(
  query: string,
  layer: Layer,
  found: readonly Found[],
  options: LookupOptions,
): LookupResult {
  const answers = found.flatMap((item) => {
    const hit: Hit | undefined =
      item.printingId !== undefined && item.region !== undefined
        ? {
            cardId: item.record.cardId,
            printingId: item.printingId,
            region: item.region,
            lang: item.region === "en" ? "en" : (options.defaultLang ?? "zh-Hant"),
          }
        : nameHit(item.record, item.name, options.defaultLang ?? "zh-Hant")
    if (!hit) return []
    // The number of the printing the hit opens: the one that matched, or the card's
    // representative printing for a name. It is the number a list of candidates shows.
    const cardNo =
      item.record.entries[hit.region]?.printings.find((printing) => printing.id === hit.printingId)
        ?.cardNo ?? ""
    return { item, hit, cardNo }
  })
  // Better matches first, in a list of candidates as among autocomplete's suggestions: of ten
  // or more only the first row is offered, and it should be the names that start with what was
  // typed. Equally good matches are listed by card number: the catalog's own order means
  // nothing to a reader.
  const hits = answers
    .toSorted(
      (a, b) =>
        a.item.rank - b.item.rank ||
        compareCardNo(a.cardNo, b.cardNo) ||
        a.item.record.order - b.item.record.order,
    )
    .map((answer) => answer.hit)
  const [only] = hits
  if (!only) return { kind: "none", query }
  if (hits.length === 1) return { kind: "card", query, layer, certain: layer <= 2, hit: only }
  return {
    kind: "choices",
    query,
    layer,
    hits: hits.slice(0, options.choiceLimit ?? (hits.length <= LIST_ALL ? LIST_ALL : LIST_FIRST)),
    total: hits.length,
  }
}

/**
 * The name of a card that a query matched. The same text can be its name in several languages
 * (風神 is printed so in Japanese and in Traditional Chinese): the reader's language then says
 * which was typed, and the first in the catalog's order does when it is none of them.
 */
function matchedName(
  record: CardRecord,
  lang: TextLang,
  matches: (name: CardName) => boolean,
): CardName | undefined {
  const found = record.names.filter(matches)
  return found.find((name) => name.lang === lang) ?? found[0]
}

export function lookup(
  records: CardRecords,
  text: string,
  options: LookupOptions = {},
): LookupResult {
  const query = text.trim()
  const flat = normalizeText(query)
  if (flat === "") return { kind: "none", query }
  const reader = options.defaultLang ?? "zh-Hant"

  const numbered: Found[] = []
  const partial: Found[] = []
  const whole: Found[] = []
  for (const record of records.list) {
    const exact = matchedName(record, reader, (name) => name.normalized === flat)
    if (exact) whole.push({ record, rank: 0, score: 0, name: exact })
    let best: Found | undefined
    for (const region of REGIONS) {
      const entry = record.entries[region]
      if (!entry) continue
      const match = matchEntry(query, entry, { edition: region, sets: records.sets[region] })
      if (!match || (best && best.rank <= match.rank)) continue
      if (match.field === "cardNo")
        best = { record, rank: match.rank, score: 0, region, printingId: match.printingId }
      else {
        const name = matchedName(record, reader, (item) =>
          match.rank === 2 ? item.normalized.startsWith(flat) : item.normalized.includes(flat),
        )
        best = { record, rank: match.rank, score: 0, ...(name ? { name } : {}) }
      }
    }
    if (best) (best.rank === 0 ? numbered : partial).push(best)
  }
  // A card number names one printing, so the evolved card it points at is shown as itself.
  if (numbered.length > 0) return settle(query, 1, numbered, options)
  if (whole.length > 0) return settle(query, 2, grouped(records, whole), options)
  if (partial.length > 0) return settle(query, 3, grouped(records, partial), options)

  const typed = Array.from(foldName(query))
  const similar: Found[] = []
  for (const record of records.list) {
    let best: Found | undefined
    for (const name of record.names) {
      // The whole name, or one part of it: the character without the title.
      for (const candidate of [name.folded, ...name.parts]) {
        const score = nameSimilarity(typed, candidate)
        if (
          score !== null &&
          (!best ||
            score > best.score ||
            // As for a name typed right: of equally close names, the one the reader reads.
            (score === best.score && name.lang === reader && best.name?.lang !== reader))
        )
          best = { record, rank: 0, score, name }
      }
    }
    if (best) similar.push(best)
  }
  return settle(query, 4, grouped(records, similar), options)
}
