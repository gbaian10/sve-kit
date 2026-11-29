import type { TFunction } from "i18next"

const KIND_ORDER = ["booster", "collaboration", "special_pack", "promo", "deck", "special"] as const

export interface SetSection<T> {
  readonly key: string
  readonly title: string
  readonly lists: readonly (readonly T[])[]
}

/**
 * The set dropdown's sections: one per snapshot `product_family.kind`, titled like the /sets page,
 * with every unlisted kind in a last "other" section so a new kind is never dropped.
 */
export function setSections<
  T extends {
    readonly code: string
    readonly publicCode?: string | undefined
    readonly kind?: string | undefined
  },
>(t: TFunction, sets: readonly T[]): SetSection<T>[] {
  const sections = KIND_ORDER.flatMap((kind): SetSection<T>[] => {
    const kindSets = sets.filter((set) => set.kind === kind)
    if (kindSets.length === 0) return []
    const title = t(`sets.kind.${kind}`)
    if (kind !== "deck") return [{ key: kind, title, lists: [kindSets] }]

    // This is display grouping only; card ownership always comes from home_set_id. The data has no deck-series field yet, so use that authored field if one is added.
    const deckGroups = new Map<string, T[]>()
    for (const set of kindSets) {
      const prefix = /^[A-Za-z]+/u.exec(set.publicCode ?? set.code)?.[0] ?? ""
      const group = deckGroups.get(prefix) ?? []
      group.push(set)
      deckGroups.set(prefix, group)
    }
    return [{ key: kind, title, lists: [...deckGroups.values()] }]
  })
  const known = new Set<string>(KIND_ORDER)
  const unknown = sets.filter((set) => !known.has(set.kind ?? ""))
  if (unknown.length) sections.push({ key: "other", title: t("sets.kind.other"), lists: [unknown] })
  return sections
}
