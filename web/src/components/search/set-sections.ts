import type { TFunction } from "i18next"

import { groupSets } from "../../domain/sets"

export interface SetSection<T> {
  readonly key: string
  readonly title: string
  readonly lists: readonly (readonly T[])[]
}

export function setSections<
  T extends {
    readonly code: string
    readonly publicCode?: string | undefined
    readonly kind?: string
  },
>(t: TFunction, sets: readonly T[]): SetSection<T>[] {
  const { main, other } = groupSets(sets)
  const sections: SetSection<T>[] = Array.from(main, ([kind, items]) => ({
    key: kind,
    title: t(`sets.kind.${kind}`),
    lists: [items],
  }))

  // Deck series have no snapshot field, so the dropdown uses the public code for separators.
  const decks = new Map<string, T[]>()
  for (const set of other.filter((item) => item.kind === "deck")) {
    const prefix = /^[A-Za-z]+/u.exec(set.publicCode ?? set.code)?.[0] ?? ""
    const group = decks.get(prefix) ?? []
    group.push(set)
    decks.set(prefix, group)
  }
  if (decks.size > 0)
    sections.push({ key: "deck", title: t("sets.kind.deck"), lists: [...decks.values()] })
  const special = other.filter((set) => set.kind === "special")
  if (special.length)
    sections.push({ key: "special", title: t("sets.kind.special"), lists: [special] })
  const unknown = other.filter((set) => set.kind !== "deck" && set.kind !== "special")
  if (unknown.length) sections.push({ key: "other", title: t("sets.kind.other"), lists: [unknown] })
  return sections
}
