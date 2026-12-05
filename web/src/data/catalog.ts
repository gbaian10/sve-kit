import { cardNoKey, cardNoLookupKey } from "../domain/cardNo"
import { type BadgeLocation, deckLocationBadges } from "../domain/deckLocation"
import type { NameSource } from "../domain/nameDisplay"
import { NORMALIZER_VERSION, normalizeText } from "../domain/normalize"
import { adoptPrPackRarity } from "../domain/prPack"
import type { QueryState } from "../domain/query/model"
import type { RarityBadge } from "../domain/rarityBadges"
import {
  apply,
  type Region,
  type ResultItem,
  type SearchEntry,
  type SearchName,
  type SearchPrinting,
  suggest,
  type Suggestion,
  type TextLang,
} from "../domain/search"
import { CatalogBudget } from "./catalog-cursor"
import { catalogWork } from "./catalog-timing"
import type { LoadedSnapshot } from "./client"
import { drain } from "./format-v3/cursor"
import type { Row } from "./format-v3/decode"
import { fail } from "./format-v3/errors"
import {
  arrayValue,
  canonicalText,
  integerValue,
  type JsonObject,
  type JsonValue,
  objectValue,
  stringValue,
} from "./format-v3/json"
import { type Fragment, mergedRowsCursor, validateCatalogCursor } from "./format-v3/reader"
import { manualReleaseDate } from "./printing-dates"
import type { CardRestriction } from "./restrictions"
import { type CardIndex, cardIndexCursor } from "./store"

/** What a list cell or suggestion row shows for one card without loading any detail file. */
export interface CardSummary {
  readonly restrictions?: readonly CardRestriction[]
  readonly cardId: string
  readonly printingId: string
  readonly faceId: string
  readonly referenceFaceId?: string
  readonly cardNo: string
  readonly region: Region
  readonly route?: { readonly cardOwner: string; readonly printingOwner: string }
  readonly intId?: number
  readonly cardNoState?: string
  readonly availableOn?: string | null
  /** True for a printing the official card database does not list; its name is a manual one. */
  readonly unlisted?: boolean
  /** The code printed at the bottom left of the card face, when the face has one. */
  readonly printedCode?: string | null
  readonly classCode: string | null
  readonly name: NameSource
  /** The card's own name when this printing prints another one (collab, event EP). */
  readonly treatedAs?: NameSource
  readonly cost: number | null
  readonly attack: number | null
  readonly defense: number | null
  readonly typeCode?: string | null
  readonly deckLocations?: readonly BadgeLocation[]
  readonly rarityCode?: string | null
  readonly premium?: boolean | null
  readonly rarity?: NameSource
  readonly rarityBadge?: RarityBadge | null
  readonly wordingPending?: boolean
  readonly engineUnsupported?: boolean
}

export interface Catalog {
  readonly index: CardIndex
  readonly entries: readonly SearchEntry[]
  /** Set codes of the snapshot, for card-number parsing. */
  readonly sets: ReadonlySet<string>
  /** Active class codes in vocabulary order. */
  readonly classCodes: readonly string[]
  readonly suggest: (text: string, edition: Region, limit: number) => Suggestion[]
  readonly results: (state: QueryState, edition: Region) => ResultItem[]
  /** The summary of a printing's front face, or undefined for an unknown printing id. */
  readonly summary: (printingId: string) => CardSummary | undefined
  /** The class label for the UI language (vocabulary translation), else the Japanese label. */
  readonly classLabel: (code: string, lang: TextLang) => string
  /** False when the snapshot's alias normalizer differs from ours, so alias hits may be missed. */
  readonly normalizerMatches: boolean
}

const LANGS: readonly TextLang[] = ["ja", "en", "zh-Hant"]

function isTextLang(value: string): value is TextLang {
  return (LANGS as readonly string[]).includes(value)
}

function isRegion(value: string): value is Region {
  return value === "jp" || value === "en"
}

/** Text of the translation a FieldTranslation points at, when the bootstrap ships it. */
function translationText(index: CardIndex, translationId: string): string | undefined {
  const translation = index.translation(translationId)
  if (!translation) return undefined
  const unit = index.textUnit(stringValue(translation["text_unit_id"]))
  return unit ? stringValue(unit["text"]) : undefined
}

export function nameOf(
  index: CardIndex,
  revision: Row,
  field: "name" | "label" = "name",
  basis: Row = revision,
): NameSource | undefined {
  const unit = index.textUnit(stringValue(revision[`${field}_unit_id`]))
  if (!unit) return undefined
  const lang = stringValue(unit["lang"])
  if (!isTextLang(lang)) return undefined
  const translations: Partial<Record<TextLang, string>> = {}
  const translationQuality: NonNullable<NameSource["translationQuality"]> = {}
  for (const entry of basis["translations"] as Row[]) {
    if (entry["field"] !== field) continue
    const target = stringValue(entry["target_lang"])
    const text = translationText(index, stringValue(entry["translation_id"]))
    if (isTextLang(target) && text !== undefined) {
      translations[target] = text
      const translation = index.translation(stringValue(entry["translation_id"]))
      translationQuality[target] = {
        lowConfidence: translation?.["low_confidence"] === true,
        jpSource: entry["basis"] === "jp_source",
      }
    }
  }
  return { original: { lang, text: stringValue(unit["text"]) }, translations, translationQuality }
}

/** The card-face name of an unlisted printing; official faces never have one. */
export function manualNameOf(index: CardIndex, printing: Row | undefined): NameSource | undefined {
  return unitName(index, printing?.["manual_name_unit_id"])
}

/**
 * The name a printing itself carries: its manual name, else its own printed name. A name
 * spelled exactly like the card's name in that region (a manual "EP", "Evolution Point") is
 * no name of its own, so the card's name and its translation show instead.
 */
export function printingOwnName(
  index: CardIndex,
  printing: Row | undefined,
  faceId: string,
  card: NameSource,
): NameSource | undefined {
  const own = manualNameOf(index, printing) ?? printedNameOf(index, printing, faceId)
  return own && own.original.text !== card.original.text ? own : undefined
}

/** A printing's own printed name, shipped only where it differs from the card's name. */
function printedNameOf(
  index: CardIndex,
  printing: Row | undefined,
  faceId: string,
): NameSource | undefined {
  const face = ((printing?.["faces"] ?? []) as Row[]).find((item) => item["face_id"] === faceId)
  if (typeof face?.["name_unit_id"] !== "string") return undefined
  // The printed name carries its own name translations, read like a revision's name.
  return nameOf(index, {
    name_unit_id: face["name_unit_id"],
    translations: face["name_translations"] ?? [],
  })
}

function unitName(index: CardIndex, unitId: Row[string] | undefined): NameSource | undefined {
  if (typeof unitId !== "string") return undefined
  const unit = index.textUnit(unitId)
  const lang = unit ? stringValue(unit["lang"]) : undefined
  return unit && lang !== undefined && isTextLang(lang)
    ? { original: { lang, text: stringValue(unit["text"]) }, translations: {} }
    : undefined
}

export const isUnlistedPrinting = (printing: Row | undefined): boolean =>
  printing?.["catalog_state"] === "unlisted"

/** Manual kinds fill textless unlisted faces without replacing official wording. */
export function printingTypeCode(
  printing: Row | undefined,
  values: Row | undefined,
): string | null {
  if (typeof values?.["type_code"] === "string") return values["type_code"]
  return isUnlistedPrinting(printing) && typeof printing?.["manual_type_code"] === "string"
    ? printing["manual_type_code"]
    : null
}

function printedCodeOf(printing: Row | undefined): string | null {
  const code = printing?.["printed_code"]
  return typeof code === "string" && code !== "" ? code : null
}

function searchName(lang: TextLang, text: string): SearchName {
  return { lang, text, normalized: normalizeText(text) }
}

function nullableInteger(value: JsonValue | undefined): number | null {
  return value === null || value === undefined ? null : integerValue(value)
}

/** The exporter and Python reader validate this object; the browser trusts verified data. */
export function badgeOf(row: JsonObject): RarityBadge | null {
  return (row["rarity_badge"] as RarityBadge | null | undefined) ?? null
}

function printingRarity(row: JsonObject) {
  return {
    code: typeof row["rarity_code"] === "string" ? row["rarity_code"] : null,
    raw: typeof row["rarity_raw"] === "string" ? row["rarity_raw"] : "",
    premium: typeof row["premium"] === "boolean" ? row["premium"] : null,
    badge: badgeOf(row),
  }
}

/** The Worker consumes one card at a time, without constructing another region's summaries. */
export function* catalogCards(
  index: CardIndex,
  cards: Iterable<Row>,
  aliasRows: readonly Row[],
  sets: ReadonlySet<string>,
  edition?: Region,
): Generator<{ readonly entry: SearchEntry; readonly summaries: readonly CardSummary[] }> {
  for (const card of catalogCardCursor(index, cards, aliasRows, sets, edition))
    if (card !== undefined) yield card
}

function* catalogCardCursor(
  index: CardIndex,
  cards: Iterable<Row>,
  aliasRows: readonly Row[],
  sets: ReadonlySet<string>,
  edition?: Region,
): Generator<
  undefined | { readonly entry: SearchEntry; readonly summaries: readonly CardSummary[] }
> {
  let visited = 0
  // Aliases of kind `card` name the card by its id without the `c:` prefix (Code has no colon).
  const aliases = new Map<string, SearchName[]>()
  for (const row of aliasRows) {
    if ((++visited & 15) === 0) yield
    if (row["kind"] !== "card") continue
    const lang = stringValue(row["lang"])
    if (!isTextLang(lang)) continue
    const cardId = `c:${stringValue(row["code"])}`
    aliases.set(cardId, [
      ...(aliases.get(cardId) ?? []),
      searchName(lang, stringValue(row["text"])),
    ])
  }
  let order = -1
  for (const card of cards) {
    if ((++visited & 15) === 0) yield
    order += 1
    const summaries: CardSummary[] = []
    const cardId = stringValue(card["id"])
    const front = index.facesOf(cardId)[0]
    if (!front) continue
    const faceId = stringValue(front["id"])
    const names: SearchName[] = []
    const seen = new Set<string>()
    const defaultPrinting: Partial<Record<Region, string>> = {}
    let classCode: string | null = null
    for (const view of card["regions"] as Row[]) {
      const region = stringValue(view["region"])
      if (!isRegion(region)) continue
      const printingId = view["default_printing_id"]
      if (typeof printingId === "string") defaultPrinting[region] = printingId
      const revision = index.displayRevision(faceId, region)
      const pending = index.wording(faceId, region)
      const printing = index.printing(typeof printingId === "string" ? printingId : "")
      const manual = manualNameOf(index, printing)
      if (!revision && !pending && !manual) continue
      const code = revision?.["class_code"]
      if (typeof code === "string") classCode = code
      const nameRow = revision ?? (pending?.["common_name"] as Row | null | undefined)
      const name = nameRow
        ? nameOf(index, nameRow)
        : manual
          ? manual
          : printing
            ? {
                original: {
                  lang: region === "jp" ? ("ja" as const) : ("en" as const),
                  text: stringValue(printing["card_no"]),
                },
                translations: {},
              }
            : undefined
      if (!name) continue
      for (const [lang, text] of [
        [name.original.lang, name.original.text] as const,
        ...(Object.entries(name.translations) as [TextLang, string][]),
      ]) {
        const key = `${lang}\u0000${text}`
        if (seen.has(key)) continue
        seen.add(key)
        names.push(searchName(lang, text))
      }
      if (edition !== undefined && region !== edition) continue
      for (const printing of index.printingsOf(cardId)) {
        if ((++visited & 15) === 0) yield
        if (printing["region"] !== region) continue
        const printedRarity = printingRarity(printing)
        const rarityCode = printedRarity.code
        const rarity =
          typeof rarityCode === "string" ? index.vocabulary("rarity", rarityCode) : undefined
        const rarityName = rarity ? nameOf(index, rarity, "label") : undefined
        const own = index.displayRevision(faceId, region, stringValue(printing["id"]))
        const ownName = own ? nameOf(index, own, "name", revision ?? own) : undefined
        // A collab or event printing keeps its printed name; the card's name stays its rule name.
        const printed = printingOwnName(index, printing, faceId, name)
        const shownName = printed ?? ownName ?? name
        if (printed) {
          const key = `${printed.original.lang}\u0000${printed.original.text}`
          if (!seen.has(key)) {
            seen.add(key)
            names.push(searchName(printed.original.lang, printed.original.text))
          }
        }
        summaries.push({
          cardId,
          engineUnsupported: card["engine_supported"] === false,
          ...(rarityName ? { rarity: rarityName } : {}),
          rarityBadge: printedRarity.badge,
          rarityCode:
            typeof rarityCode === "string" ? rarityCode : printedRarity.raw === "-" ? "-" : null,
          premium: printedRarity.premium,
          printingId: stringValue(printing["id"]),
          faceId,
          cardNo: stringValue(printing["card_no"]),
          region,
          route: {
            cardOwner: stringValue(card["home_set_id"]),
            printingOwner: stringValue(printing["home_set_id"]),
          },
          ...(typeof printing["int_id"] === "number" ? { intId: printing["int_id"] } : {}),
          ...(typeof printing["card_no_state"] === "string"
            ? { cardNoState: printing["card_no_state"] }
            : {}),
          ...(isUnlistedPrinting(printing)
            ? {
                unlisted: true,
                printedCode: printedCodeOf(printing),
                availableOn: manualReleaseDate(printing) ?? null,
              }
            : {}),
          classCode: typeof own?.["class_code"] === "string" ? own["class_code"] : null,
          name: shownName,
          ...(shownName.original.text !== name.original.text ? { treatedAs: name } : {}),
          cost: nullableInteger(own?.["cost"]),
          attack: nullableInteger(own?.["attack"]),
          defense: nullableInteger(own?.["defense"]),
          typeCode: printingTypeCode(printing, own),
          deckLocations: deckLocationBadges(
            printingTypeCode(printing, own) ?? "",
            arrayValue(own?.["special_kinds"] ?? []),
          ),
          wordingPending:
            pending !== undefined && (pending["display"] as Row)["basis"] !== "current",
        })
      }
    }
    const printings: SearchPrinting[] = []
    for (const printing of index.printingsOf(cardId)) {
      if ((++visited & 15) === 0) yield
      const region = stringValue(printing["region"])
      if (!isRegion(region) || (edition !== undefined && region !== edition)) continue
      const cardNo = stringValue(printing["card_no"])
      printings.push({
        id: stringValue(printing["id"]),
        region,
        cardNo,
        lookupKey: cardNoLookupKey(cardNo, sets),
        key: cardNoKey(cardNo, sets),
        flat: normalizeText(cardNo),
      })
    }
    const entry: SearchEntry = {
      cardId,
      classCode,
      setId: stringValue(card["home_set_id"]),
      order,
      names,
      aliases: aliases.get(cardId) ?? [],
      printings,
      defaultPrinting,
    }
    if (edition !== undefined) {
      if (printings.length === 0) continue
      const preferred = defaultPrinting[edition] ?? printings[0]?.id
      if (preferred !== undefined) defaultPrinting[edition] = preferred
      const representative = summaries.find((summary) => summary.printingId === preferred)
      yield {
        entry: { ...entry, classCode: representative ? representative.classCode : entry.classCode },
        summaries,
      }
    } else yield { entry, summaries }
  }
  yield
}

function* catalogCursor(snapshot: LoadedSnapshot, lazy = false): Generator<void, Catalog> {
  let visited = 0
  const index = yield* cardIndexCursor(snapshot)
  const sets = new Set<string>()
  for (const family of index.families) {
    sets.add(stringValue(family["code"]))
    if ((++visited & 31) === 0) yield
  }
  const classCodes: string[] = []
  for (const row of yield* mergedRowsCursor(snapshot.bootstrap, "vocabulary")) {
    if (row["kind"] === "class" && row["active"] === true) classCodes.push(stringValue(row["code"]))
    if ((++visited & 31) === 0) yield
  }
  const aliasRows = yield* mergedRowsCursor(snapshot.bootstrap, "search_alias")
  let entries: readonly SearchEntry[] | undefined
  const included = new Set<string>()
  const summaries = new Map<string, CardSummary>()
  function* populate(): Generator<void, readonly SearchEntry[]> {
    const next: SearchEntry[] = []
    for (const card of catalogCardCursor(index, index.cards, aliasRows, sets)) {
      if (card === undefined) {
        yield
        continue
      }
      if ((++visited & 31) === 0) yield
      next.push(card.entry)
      included.add(card.entry.cardId)
      for (const summary of card.summaries) {
        if (!summaries.has(summary.printingId)) summaries.set(summary.printingId, summary)
        if ((++visited & 31) === 0) yield
      }
    }
    return next
  }
  const searchEntries = (): readonly SearchEntry[] => {
    return (entries ??= drain(populate()))
  }
  // Detail readers need the full index now, but only summaries of the cards they show.
  if (!lazy) entries = yield* populate()
  const classLabel = (code: string, lang: TextLang): string => {
    const row = index.vocabulary("class", code)
    if (!row) return code
    for (const entry of row["translations"] as Row[]) {
      if (entry["target_lang"] !== lang) continue
      const text = translationText(index, stringValue(entry["translation_id"]))
      if (text !== undefined) return text
    }
    const unit = index.textUnit(stringValue(row["label_unit_id"]))
    return unit ? stringValue(unit["text"]) : code
  }
  const errataCards = new Map(
    ["jp", "en"].map((region) => [
      region,
      new Set(
        arrayValue(objectValue(snapshot.manifest["errata_card_ids"])[region] ?? []).map((id) =>
          stringValue(id),
        ),
      ),
    ]),
  )
  const search = snapshot.config["search"]
  const normalizerMatches =
    typeof search === "object" &&
    search !== null &&
    !Array.isArray(search) &&
    search["normalizer_version"] === NORMALIZER_VERSION
  yield
  return {
    index,
    get entries() {
      return searchEntries()
    },
    sets,
    classCodes,
    normalizerMatches,
    suggest: (text, edition, limit) => suggest(text, searchEntries(), { edition, sets, limit }),
    results: (state, edition) =>
      apply(
        state,
        state.errataOnly
          ? searchEntries().filter((entry) => errataCards.get(edition)?.has(entry.cardId) === true)
          : searchEntries(),
        { edition, sets },
      ),
    summary: (printingId) => {
      if (!summaries.has(printingId)) {
        const printing = index.printing(printingId)
        const card = printing ? index.card(stringValue(printing["card_id"])) : undefined
        if (card && !included.has(stringValue(card["id"])))
          catalogWork("catalogSummary", () => {
            for (const result of catalogCards(index, [card], [], sets))
              for (const summary of result.summaries) summaries.set(summary.printingId, summary)
            included.add(stringValue(card["id"]))
          })
      }
      return summaries.get(printingId)
    },
    classLabel,
  }
}

const catalogs = new WeakMap<LoadedSnapshot, Catalog>()
const prepared = new WeakSet<LoadedSnapshot>()
const printingBases = new WeakMap<LoadedSnapshot, LoadedSnapshot>()

function createCatalog(snapshot: LoadedSnapshot): Catalog {
  return drain(catalogCursor(snapshot))
}

/** One catalog per loaded snapshot object; a reload that swaps the snapshot rebuilds it. */
export function catalogOf(snapshot: LoadedSnapshot): Catalog {
  let catalog = catalogs.get(snapshot)
  if (!catalog) {
    catalog = catalogWork("catalogOf", () => createCatalog(snapshot))
    catalogs.set(snapshot, catalog)
  }
  return catalog
}

/** Only printing completion can reuse search membership; revisions need a full catalog. */
export function preparePrintingOverlay(
  snapshot: LoadedSnapshot,
  previous: LoadedSnapshot,
  additions: readonly Fragment[],
): void {
  if (snapshot.manifestHash !== previous.manifestHash || snapshot.region !== previous.region)
    fail("shape", "printing overlay changed snapshot scope")
  if (
    snapshot.bootstrap.length !== previous.bootstrap.length + additions.length ||
    previous.bootstrap.some((part, i) => snapshot.bootstrap[i] !== part) ||
    additions.some((part, i) => snapshot.bootstrap[previous.bootstrap.length + i] !== part)
  )
    fail("shape", "printing overlay must only append its additions")
  const base = catalogOf(previous)
  const fragments = new Map<string, Fragment[]>()
  const identities = new Set(previous.bootstrap.map((part) => part.identity))
  // A printing's own printed name ships its text and translations beside the print rows
  // (global detail).
  const texts = new Map<string, Row>()
  const translations = new Map<string, Row>()
  for (const part of additions) {
    const file = snapshot.files.get(part.file)
    const owner = objectValue(part.value["owner"])
    const text = part.table === "text_unit" || part.table === "translation"
    if (
      !file ||
      file["purpose"] !== "print" ||
      (file["region"] !== "jp" && file["region"] !== "en") ||
      part.value["file_sha256"] !== file["sha256"] ||
      part.value["purpose"] !== "print" ||
      part.value["region"] !== file["region"] ||
      part.value["partition"] !== (text ? "detail" : "bootstrap") ||
      part.value["base"] !== null ||
      owner["kind"] !== (text ? "global" : "home_set") ||
      !["printing", "printing_product", "text_unit", "translation"].includes(part.table) ||
      identities.has(part.identity) ||
      part.identity !==
        canonicalText([
          part.file,
          part.table,
          owner,
          file["region"] ?? null,
          file["purpose"] ?? null,
          part.value["segment"] ?? null,
          part.value["partition"] ?? null,
        ]) ||
      !arrayValue(file["row_counts"]).some(
        (count) =>
          canonicalText(count) ===
          canonicalText([
            part.table,
            owner["kind"] ?? null,
            owner["id"] ?? null,
            part.value["partition"] ?? null,
            part.value["segment"] ?? null,
            part.rows.length,
          ]),
      )
    )
      fail("shape", "printing overlay requires regional print bootstrap fragments")
    identities.add(part.identity)
    if (text)
      for (const row of part.rows)
        (part.table === "text_unit" ? texts : translations).set(stringValue(row["id"]), row)
    if (part.table !== "printing") continue
    const key = stringValue(owner["id"])
    const parts = fragments.get(key)
    if (parts) parts.push(part)
    else fragments.set(key, [part])
  }
  // An owner is indexed once, so a cold provisional route stays linear in the print rows.
  const owners = new Map<string, ReadonlyMap<string, Row>>()
  const completed = new Map<string, Row | undefined>()
  const printing = (id: string): Row | undefined => {
    if (completed.has(id)) return completed.get(id)
    const known = base.index.printing(id)
    if (!known) {
      completed.set(id, undefined)
      return undefined
    }
    const owner = stringValue(known["home_set_id"])
    let rows = owners.get(owner)
    if (!rows) {
      const indexed = new Map<string, Row>()
      for (const fragment of fragments.get(owner) ?? [])
        for (const row of fragment.rows) {
          const key = stringValue(row["id"])
          const identity = base.index.printing(key)
          if (
            !identity ||
            identity["home_set_id"] !== owner ||
            ["card_id", "region", "card_no"].some((field) => row[field] !== identity[field]) ||
            indexed.has(key)
          )
            fail("shape", "printing overlay differs from its catalog identity")
          indexed.set(
            key,
            adoptPrPackRarity(
              { ...identity, ...row, home_set_id: owner },
              stringValue(base.index.family(owner)?.["code"] ?? ""),
            ),
          )
        }
      rows = indexed
      owners.set(owner, rows)
    }
    const full = rows.get(id) ?? known
    completed.set(id, full)
    return full
  }
  const index: CardIndex = {
    ...base.index,
    textUnit: (id) => base.index.textUnit(id) ?? texts.get(id),
    translation: (id) => base.index.translation(id) ?? translations.get(id),
    printing,
    printingsOf: (cardId) =>
      base.index.printingsOf(cardId).map((row) => printing(stringValue(row["id"])) ?? row),
    printingByCardNo: (region, cardNo) => {
      const row = base.index.printingByCardNo(region, cardNo)
      return row ? printing(stringValue(row["id"])) : undefined
    },
  }
  const summaries = new Map<string, CardSummary>()
  catalogs.set(snapshot, {
    index,
    get entries() {
      return base.entries
    },
    sets: base.sets,
    classCodes: base.classCodes,
    normalizerMatches: base.normalizerMatches,
    suggest: base.suggest,
    results: base.results,
    classLabel: base.classLabel,
    summary: (id) => {
      const cached = summaries.get(id)
      if (cached) return cached
      const row = printing(id)
      if (!row || row === base.index.printing(id)) return base.summary(id)
      const card = index.card(stringValue(row["card_id"]))
      if (!card) return undefined
      return catalogWork("printingSummary", () => {
        for (const result of catalogCards(index, [card], [], base.sets))
          for (const summary of result.summaries) summaries.set(summary.printingId, summary)
        return summaries.get(id)
      })
    },
  })
  printingBases.set(snapshot, printingBases.get(previous) ?? previous)
}

/** Add only the print fragments missing from the input snapshot. */
export function appendPrintings(
  snapshot: LoadedSnapshot,
  parts: readonly Fragment[],
): LoadedSnapshot {
  const present = new Set(snapshot.bootstrap.map((part) => part.identity))
  const additions = parts.filter((part) => !present.has(part.identity))
  if (!additions.length) return snapshot
  const next = { ...snapshot, bootstrap: [...snapshot.bootstrap, ...additions] }
  preparePrintingOverlay(next, snapshot, additions)
  return next
}

const comparedCatalogs = new WeakMap<
  LoadedSnapshot,
  WeakMap<LoadedSnapshot, Promise<LoadedSnapshot>>
>()

/** Reuse regional catalog membership independently of the print bands pinned for one card. */
export async function printingBase(
  snapshot: LoadedSnapshot,
  current: LoadedSnapshot | null,
): Promise<LoadedSnapshot> {
  if (!current || current === snapshot || current.manifestHash !== snapshot.manifestHash)
    return snapshot
  const source = printingBases.get(current) ?? current
  let comparisons = comparedCatalogs.get(snapshot)
  if (!comparisons) {
    comparisons = new WeakMap()
    comparedCatalogs.set(snapshot, comparisons)
  }
  const cache = comparisons
  let prepared = cache.get(source)
  if (!prepared) {
    const present = new Set(snapshot.bootstrap.map((part) => part.identity))
    const additions = source.bootstrap.filter((part) => !present.has(part.identity))
    if (!additions.length) prepared = Promise.resolve(snapshot)
    else {
      const combined = { ...snapshot, bootstrap: [...snapshot.bootstrap, ...additions] }
      prepared = prepareCatalog(combined, () => {}, false)
        .then(() => combined)
        .catch((error: unknown) => {
          cache.delete(source)
          throw error
        })
    }
    cache.set(source, prepared)
  }
  const base = await prepared
  return source === current
    ? base
    : appendPrintings(base, current.bootstrap.slice(source.bootstrap.length))
}

/** Digest-checked local records reuse their prior validation; construction still stays private. */
export async function prepareCatalog(
  snapshot: LoadedSnapshot,
  check: () => void,
  validate = true,
): Promise<void> {
  check()
  if (prepared.has(snapshot)) return
  const budget = new CatalogBudget(check)
  try {
    if (validate) await budget.drain(validateCatalogCursor(snapshot.bootstrap), "validate")
    const catalog =
      catalogs.get(snapshot) ?? (await budget.drain(catalogCursor(snapshot, true), "catalogOf"))
    check()
    catalogs.set(snapshot, catalog)
    prepared.add(snapshot)
  } finally {
    budget.close()
  }
}
