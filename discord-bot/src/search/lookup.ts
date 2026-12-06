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
  /** The catalog language of that name, before the reader's settled a shared spelling. */
  readonly matchedLang?: TextLang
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
  /** Reader language for JP card-number hits and names that do not tell theirs. */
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
  /** The evolution whose match the base card represents. */
  readonly matchedEvolution?: CardRecord
}

/** The printing a name of that language is read on: EN for English where the card has one. */
function nameRegion(record: CardRecord, lang: TextLang | undefined): Region {
  const preferred: Region = lang === "en" ? "en" : "jp"
  return record.entries[preferred] ? preferred : preferred === "jp" ? "en" : "jp"
}

/** That printing and its card number, the one a list of candidates shows. */
function namePrinting(record: CardRecord, lang: TextLang | undefined) {
  const region = nameRegion(record, lang)
  const entry = record.entries[region]
  const printingId = entry ? representativePrinting(entry, region) : undefined
  if (!entry || printingId === undefined) return undefined
  const cardNo = entry.printings.find((printing) => printing.id === printingId)?.cardNo ?? ""
  return { region, printingId, cardNo }
}

// 風神 is a card's name in Japanese and in Chinese, C.C. in English too: the reader's language
// says which was typed, and for a spelling of both printings which of them to open as well.
function typedLang(item: Found, name: CardName, reader: TextLang): TextLang {
  const { record } = item
  // An evolved name can point to its base: the spelling is that of the card that matched.
  const spelled = (item.matchedEvolution ?? record).names
    .filter((other) => other.normalized === name.normalized)
    .map((other) => other.lang)
  const open =
    spelled.includes(reader) || new Set(spelled.map((lang) => nameRegion(record, lang))).size > 1
  // Japanese is read on the JP printing alone and English on the EN one.
  const readable =
    reader === "zh-Hant" || nameRegion(record, reader) === (reader === "en" ? "en" : "jp")
  return open && readable ? reader : name.lang
}

function nameHit(item: Found, reader: TextLang): Hit | undefined {
  const { record, name } = item
  const lang = name && typedLang(item, name, reader)
  const printing = namePrinting(record, lang)
  if (!printing) return undefined
  return {
    cardId: record.cardId,
    printingId: printing.printingId,
    region: printing.region,
    lang: lang ?? (printing.region === "en" ? "en" : reader),
    ...(name ? { matched: name.text, matchedLang: name.lang } : {}),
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
          matchedEvolution: item.record,
          ...(item.name ? { name: item.name } : {}),
        }
      : item
    const known = groups.get(own.record.cardId)
    if (
      !known ||
      own.rank < known.rank ||
      (own.rank === known.rank &&
        (own.score > known.score ||
          (own.score === known.score &&
            known.matchedEvolution !== undefined &&
            own.matchedEvolution === undefined)))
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
  const reader = options.defaultLang ?? "zh-Hant"
  const answers = found.flatMap((item) => {
    const { record } = item
    if (item.printingId !== undefined && item.region !== undefined) {
      const { region, printingId } = item
      const cardNo =
        record.entries[region]?.printings.find((printing) => printing.id === printingId)?.cardNo ??
        ""
      const hit: Hit = {
        cardId: record.cardId,
        printingId,
        region,
        lang: region === "en" ? "en" : reader,
      }
      return { item, hit, cardNo }
    }
    // A name is listed under the number of the printing its catalog language is read on, so
    // the order of a list is the same whoever asks.
    const listed = namePrinting(record, item.name?.lang)
    const hit = nameHit(item, reader)
    return listed && hit ? { item, hit, cardNo: listed.cardNo } : []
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

export function lookup(
  records: CardRecords,
  text: string,
  options: LookupOptions = {},
): LookupResult {
  const query = text.trim()
  const flat = normalizeText(query)
  if (flat === "") return { kind: "none", query }

  const numbered: Found[] = []
  const partial: Found[] = []
  const whole: Found[] = []
  for (const record of records.list) {
    const exact = record.names.find((name) => name.normalized === flat)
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
        const name = record.names.find((item) =>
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
        if (score !== null && (!best || score > best.score)) best = { record, rank: 0, score, name }
      }
    }
    if (best) similar.push(best)
  }
  return settle(query, 4, grouped(records, similar), options)
}
