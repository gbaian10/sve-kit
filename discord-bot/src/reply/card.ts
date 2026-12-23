import {
  type AnnotatedText,
  type SelectedText,
  sharedAnnotatedTextResolver,
} from "../../../web/src/data/annotated-text"
import { type CardSummary, nameOf } from "../../../web/src/data/catalog"
import { arrayValue, type JsonObject, stringValue } from "../../../web/src/data/format-v3/json"
import { printingPath } from "../../../web/src/domain/cardRoute"
import { classStyle, type DesignClass } from "../../../web/src/domain/classes"
import type { NameSource } from "../../../web/src/domain/nameDisplay"
import type { Region, TextLang } from "../../../web/src/domain/search"
import { representativePrinting } from "../../../web/src/domain/search-match"
import { markerPieces } from "../../../web/src/domain/textMarkers"
import type { CardData, RegionData } from "../data/load"
import { type CardRecord, REGIONS } from "../search/records"
import type { CardState } from "./custom-id"
import { stringsOf } from "./strings"

// Everything one card reply shows, read from the snapshot. No Discord shapes here: `message.ts`
// lays this out.

export interface PrintingOption {
  readonly intId: number
  readonly cardNo: string
  readonly rarity?: string
  readonly current: boolean
}

/** Another card the text mentions by name. */
export interface RelatedCard {
  readonly state: CardState
  readonly name: string
  readonly cardNo: string
  /** For the class icon on its control. */
  readonly designClass: DesignClass
}

/** Where the shown translation comes from, over the parts of the text that say something. */
export interface TranslationStatus {
  /** Some part is a machine translation (neither official nor the project's own). */
  readonly machine: boolean
  /** Some part is marked low confidence: it still wants a proofreader. */
  readonly lowConfidence: boolean
}

export interface CardView {
  /** The state actually shown: an unavailable language falls back to the printing's own. */
  readonly state: CardState
  readonly cardId: string
  readonly region: Region
  readonly name: string
  /** The printed name, when `name` is a translation of it. */
  readonly originalName?: string
  readonly classLabel?: string
  /** The site's colour and icon family for the class; neutral when the face has none. */
  readonly designClass: DesignClass
  readonly typeLabel?: string
  readonly cost: number | null
  readonly attack: number | null
  readonly defense: number | null
  readonly kinds: readonly string[]
  readonly traits: readonly string[]
  /**
   * Card text with its markers still in place, in the parts the snapshot keeps it in: the effect,
   * then each section (a token's definition, for one). Empty for a card without text; null when
   * it could not be read.
   */
  readonly effect: readonly string[] | null
  /** Present when the text is shown in translation. */
  readonly translation?: TranslationStatus
  /** Cards the text mentions, each once, in the order they appear; never the card itself. */
  readonly related: readonly RelatedCard[]
  readonly cardNo: string
  readonly rarity?: string
  readonly faceCount: number
  /** Where each language button leads; null when the card has no such text. */
  readonly languages: Record<TextLang, CardState | null>
  /** The other card of a base/evolved pair. */
  readonly evolve?: { readonly to: "evolved" | "base"; readonly state: CardState }
  /** The card's printings in this region, in snapshot order. */
  readonly printings: readonly PrintingOption[]
  /** Card page path on the site, with the edition parameter. */
  readonly sitePath: string
  /** Large card image, relative to the export root. */
  readonly imagePath: string
  readonly dataVersion: string
}

/**
 * The number a printing is listed under, as on the site: its card number, else the code printed
 * on it, else the words for having none. A few promotional printings have no number, and
 * Discord refuses a message whose select option or button has an empty label.
 */
export function listedNumber(
  printing: Pick<CardSummary, "cardNo" | "printedCode">,
  lang: TextLang,
): string {
  return [printing.cardNo, printing.printedCode].find(Boolean) ?? stringsOf(lang).noCardNo
}

const ORIGINAL: Record<Region, TextLang> = { jp: "ja", en: "en" }
const OTHER_REGION: Record<Region, Region> = { jp: "en", en: "jp" }

function textIn(name: NameSource | undefined, lang: TextLang): string | undefined {
  if (!name) return undefined
  return name.original.lang === lang ? name.original.text : name.translations[lang]
}

/** The printing a card opens as in a region, when it has one there. */
export function defaultPrinting(
  record: CardRecord | undefined,
  region: Region,
): string | undefined {
  const entry = record?.entries[region]
  return entry
    ? (entry.defaultPrinting[region] ?? representativePrinting(entry, region))
    : undefined
}

interface EffectText {
  readonly parts: readonly string[]
  readonly translation?: TranslationStatus
  /** The cards the text names, in order of appearance. */
  readonly mentioned: readonly Mention[]
}

/** A card named in card text, and the name concept that names it: a card has one per face. */
interface Mention {
  readonly cardId: string
  readonly conceptId: string
}

/**
 * Whether a section only defines a token: its name, class, type, traits, cost and stats, with
 * no sentence of its own. Read from the text's annotations, which mark the name, the vocabulary
 * terms and the traits; what is left once those and the cost/stat/class markers are taken out
 * must hold no letters. Such a line is assembled from adopted names, so it has nothing that a
 * translator could have got wrong.
 */
export function isTokenDefinition(shown: AnnotatedText, selected: SelectedText): boolean {
  const text = shown.unit["text"]
  const occurrences = shown.annotation?.["occurrences"]
  if (typeof text !== "string" || !Array.isArray(occurrences)) return false
  const traits = new Set(
    selected.concepts.filter((concept) => concept["category"] === "trait").map((c) => c["id"]),
  )
  const covered = Array.from({ length: text.length }, () => false)
  let named = false
  for (const occurrence of occurrences) {
    if (typeof occurrence !== "object" || occurrence === null || Array.isArray(occurrence)) continue
    const reference = occurrence["reference"]
    if (typeof reference !== "object" || reference === null || Array.isArray(reference)) continue
    const kind = reference["kind"]
    const isName = kind === "card_name"
    if (!isName && kind !== "vocabulary" && !(kind === "glossary" && traits.has(reference["key"])))
      continue
    named ||= isName
    const ranges = occurrence["ranges"]
    if (!Array.isArray(ranges)) continue
    for (const range of ranges) {
      if (typeof range !== "object" || range === null || Array.isArray(range)) continue
      const { start, end } = range
      if (typeof start === "number" && typeof end === "number") covered.fill(true, start, end)
    }
  }
  if (!named) return false
  for (const piece of markerPieces(text))
    if (piece.kind === "marker" && piece.marker.kind !== "keyword")
      covered.fill(true, piece.start, piece.end)
  const rest = Array.from(text)
  let offset = 0
  return rest.every((char) => {
    const at = offset
    offset += char.length
    return covered[at] === true || !/\p{L}/u.test(char)
  })
}

async function effectOf(
  data: RegionData,
  revisionId: string,
  lang: TextLang,
): Promise<EffectText | null> {
  const resolver = sharedAnnotatedTextResolver(data.client)
  const owner: JsonObject = { kind: "face_revision", id: revisionId }
  const translation = { shown: false, machine: false, lowConfidence: false }
  const mentioned: Mention[] = []
  const read = (field: "effect" | "section", selected: SelectedText | null): string => {
    if (!selected) return ""
    for (const concept of selected.concepts) {
      const conceptId = concept["id"]
      if (concept["category"] !== "card_name" || typeof conceptId !== "string") continue
      for (const cardId of arrayValue(concept["card_ids"]))
        if (
          typeof cardId === "string" &&
          !mentioned.some((seen) => seen.cardId === cardId && seen.conceptId === conceptId)
        )
          mentioned.push({ cardId, conceptId })
    }
    const shown = selected.translated?.unit["lang"] === lang ? selected.translated : undefined
    if (!shown) return stringValue(selected.original.unit["text"] ?? "")
    translation.shown = true
    // A token definition line has no wording of its own to judge (see `isTokenDefinition`).
    if (!(field === "section" && isTokenDefinition(shown, selected))) {
      const origin = selected.translation?.["origin"]
      if (origin !== "official" && origin !== "project") translation.machine = true
      if (selected.translation?.["low_confidence"] === true) translation.lowConfidence = true
    }
    return stringValue(shown.unit["text"] ?? "")
  }
  try {
    const selected = await resolver.resolve({ owner, field: "effect", ordinal: null }, lang)
    if (!selected) return null
    const parts = [read("effect", selected)]
    for (const section of selected.originalSections ?? []) {
      const text = read(
        "section",
        await resolver.resolve({ owner, field: "section", ordinal: section.ordinal }, lang),
      )
      parts.push(section.label === undefined ? text : `${section.label}\n${text}`)
    }
    const { shown, machine, lowConfidence } = translation
    return {
      parts: parts.filter((part) => part !== ""),
      ...(shown ? { translation: { machine, lowConfidence } } : {}),
      mentioned,
    }
  } catch {
    // A text that fails validation or loading leaves the rest of the card readable.
    return null
  }
}

/** The card a control state points at, or null when its printing is not in the loaded snapshot. */
export async function readCardView(
  data: CardData,
  wanted: CardState,
  origin?: CardState,
): Promise<CardView | null> {
  const ref = data.printingByIntId.get(wanted.intId)
  if (!ref) return null
  const regionData = data.regions[ref.region]
  const { catalog } = regionData
  const { index } = catalog
  const front = catalog.summary(ref.printingId)
  if (!front) return null
  const record = data.records.byId.get(ref.cardId)
  const faces = index.facesOf(ref.cardId)
  const face = wanted.face < faces.length ? wanted.face : 0
  const faceId = stringValue(faces[face]?.["id"] ?? front.faceId)
  const revision =
    index.displayRevision(faceId, ref.region, ref.printingId) ??
    index.displayRevision(faceId, ref.region)
  const name: NameSource =
    face === 0 ? front.name : ((revision ? nameOf(index, revision) : undefined) ?? front.name)

  const original = ORIGINAL[ref.region]
  const otherOriginal = ORIGINAL[ref.region === "jp" ? "en" : "jp"]
  // A printing shows its own region's text or the Traditional Chinese translation of it.
  let lang: TextLang = wanted.lang === otherOriginal ? original : wanted.lang
  if (lang !== original && textIn(front.name, lang) === undefined) lang = original

  const label = (kind: string, code: unknown): string | undefined => {
    if (typeof code !== "string") return undefined
    const row = index.vocabulary(kind, code)
    const source = row ? nameOf(index, row, "label") : undefined
    return textIn(source, lang) ?? source?.original.text ?? code
  }
  const labels = (kind: string, codes: unknown): string[] =>
    Array.isArray(codes) ? codes.flatMap((code) => label(kind, code) ?? []) : []
  const number = (value: unknown, fallback: number | null): number | null =>
    typeof value === "number" ? value : fallback

  const effect =
    typeof revision?.["id"] === "string" ? await effectOf(regionData, revision["id"], lang) : null

  const stateOf = (printingId: string | undefined, region: Region, to: TextLang, at: number) => {
    const intId =
      printingId === undefined ? undefined : data.regions[region].catalog.summary(printingId)?.intId
    return intId === undefined ? null : { intId, lang: to, face: at }
  }
  const originalPrinting = origin && data.printingByIntId.get(origin.intId)
  const printingIn = (region: Region) => {
    if (ref.region === region) return ref.printingId
    // Crossing regions for language uses the default counterpart. Its return button should
    // restore the printing the reader started on, including an alternate printing.
    if (
      originalPrinting?.cardId === ref.cardId &&
      originalPrinting.region === region &&
      defaultPrinting(record, ref.region) === ref.printingId
    )
      return originalPrinting.printingId
    return defaultPrinting(record, region)
  }
  const jpPrinting = printingIn("jp")
  const enPrinting = printingIn("en")
  // Traditional Chinese is a translation of the JP text, so it shows on the JP printing when the
  // card has one.
  const zhRegion: Region = jpPrinting !== undefined ? "jp" : "en"
  const zhPrinting = jpPrinting ?? enPrinting
  const zhSummary: CardSummary | undefined =
    zhPrinting === undefined ? undefined : data.regions[zhRegion].catalog.summary(zhPrinting)
  const languages: Record<TextLang, CardState | null> = {
    ja: stateOf(jpPrinting, "jp", "ja", face),
    en: stateOf(enPrinting, "en", "en", face),
    "zh-Hant":
      textIn(zhSummary?.name, "zh-Hant") === undefined
        ? null
        : stateOf(zhPrinting, zhRegion, "zh-Hant", face),
  }

  const pairedId = record?.evolvedId ?? record?.baseId
  const paired = pairedId === undefined ? undefined : data.records.byId.get(pairedId)
  const pairedRegion: Region = paired?.entries[ref.region] ? ref.region : zhRegion
  const pairedState = stateOf(defaultPrinting(paired, pairedRegion), pairedRegion, lang, 0)

  // A base card and its evolved card of the same name are one entry here as in a search: the
  // base card, which carries the button to the evolved one.
  const baseOf = (cardId: string) => data.records.byId.get(cardId)?.baseId ?? cardId
  // Which cards a text names does not depend on the language shown, and only JP text is annotated
  // with card names: an EN printing takes them from the JP text of the same face.
  let mentions = effect?.mentioned ?? []
  if (ref.region !== "jp" && jpPrinting !== undefined) {
    const jp = data.regions.jp
    const jpFaceId = jp.catalog.index.facesOf(ref.cardId)[face]?.["id"]
    const jpRevision =
      typeof jpFaceId === "string"
        ? (jp.catalog.index.displayRevision(jpFaceId, "jp", jpPrinting) ??
          jp.catalog.index.displayRevision(jpFaceId, "jp"))
        : undefined
    const source =
      typeof jpRevision?.["id"] === "string" ? await effectOf(jp, jpRevision["id"], "ja") : null
    if (source) mentions = source.mentioned
  }
  // A two-faced card has a name on each face, and the text names one of them. The face is the
  // one whose revision carries that name concept, in whichever region records it.
  const faceNamed = (cardId: string, conceptId: string): number => {
    for (const region of REGIONS) {
      const faces = data.regions[region].catalog.index
      const at = faces.facesOf(cardId).findIndex((row) => {
        const faceId = row["id"]
        return (
          typeof faceId === "string" &&
          faces.displayRevision(faceId, region)?.["name_concept_id"] === conceptId
        )
      })
      if (at > 0) return at
    }
    return 0
  }
  const related: RelatedCard[] = []
  const listed = new Set<string>()
  for (const mentioned of mentions) {
    // The card's own faces have their button already.
    if (baseOf(mentioned.cardId) === baseOf(ref.cardId)) continue
    const at = faceNamed(mentioned.cardId, mentioned.conceptId)
    const cardId = at > 0 ? mentioned.cardId : baseOf(mentioned.cardId)
    const key = `${cardId}:${String(at)}`
    if (listed.has(key)) continue
    listed.add(key)
    const mentionedRecord = data.records.byId.get(cardId)
    // Its printing of this region when it has one, so that the edition stays the same.
    const region: Region = mentionedRecord?.entries[ref.region]
      ? ref.region
      : OTHER_REGION[ref.region]
    const other = data.regions[region].catalog
    const printingId = defaultPrinting(mentionedRecord, region)
    const state = stateOf(printingId, region, lang, at)
    const summary = printingId === undefined ? undefined : other.summary(printingId)
    if (!state || !summary) continue
    const backId = at > 0 ? other.index.facesOf(cardId)[at]?.["id"] : undefined
    const back =
      typeof backId === "string" ? other.index.displayRevision(backId, region) : undefined
    const name = (back ? nameOf(other.index, back) : undefined) ?? summary.name
    const classCode = back?.["class_code"]
    related.push({
      state,
      name: textIn(name, lang) ?? name.original.text,
      cardNo: listedNumber(summary, lang),
      designClass: classStyle(typeof classCode === "string" ? classCode : summary.classCode),
    })
  }

  const printings: PrintingOption[] = []
  for (const row of index.printingsOf(ref.cardId)) {
    if (row["region"] !== ref.region || typeof row["id"] !== "string") continue
    const summary = catalog.summary(row["id"])
    if (summary?.intId === undefined) continue
    const rarity = textIn(summary.rarity, lang) ?? summary.rarity?.original.text
    printings.push({
      intId: summary.intId,
      cardNo: listedNumber(summary, lang),
      ...(rarity !== undefined ? { rarity } : {}),
      current: summary.printingId === ref.printingId,
    })
  }

  const shownName = textIn(name, lang) ?? name.original.text
  const rarity = textIn(front.rarity, lang) ?? front.rarity?.original.text
  const classCode =
    typeof revision?.["class_code"] === "string"
      ? revision["class_code"]
      : face === 0
        ? front.classCode
        : null
  const classLabel = classCode === null ? undefined : catalog.classLabel(classCode, lang)
  const typeLabel = label("type", revision?.["type_code"] ?? (face === 0 ? front.typeCode : null))
  return {
    state: { intId: wanted.intId, lang, face },
    cardId: ref.cardId,
    region: ref.region,
    name: shownName,
    ...(shownName !== name.original.text ? { originalName: name.original.text } : {}),
    ...(classLabel !== undefined ? { classLabel } : {}),
    designClass: classStyle(classCode),
    ...(typeLabel !== undefined ? { typeLabel } : {}),
    cost: number(revision?.["cost"], face === 0 ? front.cost : null),
    attack: number(revision?.["attack"], face === 0 ? front.attack : null),
    defense: number(revision?.["defense"], face === 0 ? front.defense : null),
    kinds: labels("special_kind", revision?.["special_kinds"]),
    traits: labels("trait", revision?.["traits"]),
    effect: effect?.parts ?? null,
    ...(effect?.translation ? { translation: effect.translation } : {}),
    related,
    cardNo: listedNumber(front, lang),
    ...(rarity !== undefined ? { rarity } : {}),
    faceCount: faces.length,
    languages,
    ...(pairedState && record
      ? { evolve: { to: record.evolvedId !== undefined ? "evolved" : "base", state: pairedState } }
      : {}),
    printings,
    sitePath: `${printingPath(front)}${ref.region === "en" ? "?ed=en" : ""}`,
    imagePath: `images/card_l/${String(wanted.intId)}${face > 0 ? `-f${String(face)}` : ""}.webp`,
    dataVersion: data.dataVersion,
  }
}
