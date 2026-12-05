import type { Region, SearchEntry, TextLang } from "../../../web/src/domain/search"
import { foldName, nameParts } from "./fuzzy"

// The JP and EN catalogs each know only their own card numbers and (in real data) their own names,
// so a lookup needs both, merged by card id.

export const REGIONS: readonly Region[] = ["jp", "en"]

/** One region's search entries, as `catalogOf(snapshot)` yields them. */
export interface RegionSource {
  readonly region: Region
  readonly entries: readonly SearchEntry[]
  /** Set codes of that region's snapshot, for card-number parsing. */
  readonly sets: ReadonlySet<string>
  /** Whether the card's front face is an evolved card there (`special_kinds` has `evolve`). */
  readonly isEvolved: (cardId: string) => boolean
}

export interface CardName {
  readonly lang: TextLang
  readonly text: string
  /** `normalizeText(text)`, the form web's matcher compares. */
  readonly normalized: string
  /** `foldName(text)` as code points, for typo matching. */
  readonly folded: readonly string[]
  /** `nameParts(text)`: the parts of the name that are typed on their own, for typo matching. */
  readonly parts: readonly (readonly string[])[]
}

export interface CardRecord {
  readonly cardId: string
  /** JP catalog order first, then cards only the EN catalog has. */
  readonly order: number
  readonly names: readonly CardName[]
  readonly entries: Partial<Record<Region, SearchEntry>>
  readonly evolved: boolean
  /** On an evolved card: the one base card sharing a name with it. */
  baseId?: string
  /** On a base card: its evolved counterpart, when exactly one card pairs with it. */
  evolvedId?: string
}

export interface CardRecords {
  readonly list: readonly CardRecord[]
  readonly byId: ReadonlyMap<string, CardRecord>
  readonly sets: Record<Region, ReadonlySet<string>>
}

export function buildRecords(sources: readonly RegionSource[]): CardRecords {
  const byId = new Map<string, CardRecord>()
  const list: CardRecord[] = []
  const sets: Record<Region, ReadonlySet<string>> = { jp: new Set(), en: new Set() }
  for (const region of REGIONS) {
    const source = sources.find((item) => item.region === region)
    if (!source) continue
    sets[region] = source.sets
    for (const entry of source.entries) {
      let record = byId.get(entry.cardId)
      if (!record) {
        record = {
          cardId: entry.cardId,
          order: list.length,
          names: [],
          entries: {},
          evolved: source.isEvolved(entry.cardId),
        }
        byId.set(entry.cardId, record)
        list.push(record)
      }
      record.entries[region] = entry
      const names = record.names as CardName[]
      // Aliases are nicknames (deferred); web's matcher still reads them, so guesses do too.
      for (const name of [...entry.names, ...entry.aliases]) {
        if (name.normalized === "") continue
        if (names.some((known) => known.lang === name.lang && known.text === name.text)) continue
        names.push({
          ...name,
          folded: Array.from(foldName(name.text)),
          parts: nameParts(name.text),
        })
      }
    }
  }
  pairEvolved(list)
  return { list, byId, sets }
}

/**
 * A base card and the evolved card of the same name answer a name query as one card (the snapshot
 * has no evolve relation yet). Only a name with exactly one base card pairs, so nothing is guessed.
 */
function pairEvolved(records: readonly CardRecord[]): void {
  const sameName = new Map<string, CardRecord[]>()
  for (const record of records)
    for (const name of record.names) {
      const key = `${name.lang}\u0000${name.normalized}`
      const group = sameName.get(key)
      if (group) group.push(record)
      else sameName.set(key, [record])
    }
  const evolvedOf = new Map<string, Set<string>>()
  for (const group of sameName.values()) {
    const bases = group.filter((record) => !record.evolved)
    const base = bases[0]
    if (bases.length !== 1 || !base) continue
    for (const record of group) {
      if (!record.evolved) continue
      record.baseId ??= base.cardId
      if (record.baseId !== base.cardId) continue
      const paired = evolvedOf.get(base.cardId) ?? new Set<string>()
      paired.add(record.cardId)
      evolvedOf.set(base.cardId, paired)
    }
  }
  for (const record of records) {
    const paired = evolvedOf.get(record.cardId)
    const only = paired?.size === 1 ? [...paired][0] : undefined
    if (only !== undefined) record.evolvedId = only
  }
}
