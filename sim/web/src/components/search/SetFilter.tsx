import { useTranslation } from "react-i18next"

import type { SearchOptions } from "../../data"
import type { NameSource } from "../../domain/nameDisplay"
import type { TextLang } from "../../domain/search"
import { setCaption, setLabel } from "../../domain/sets"
import { FacetFilter } from "./FacetFilter"
import { Toggle } from "./FilterControls"
import { setSections } from "./set-sections"

interface SetOption {
  readonly code: string
  readonly publicCode?: string
  readonly kind?: string
  readonly name: NameSource
}

export function SetFilter({
  sets,
  quickSets,
  counts,
  textLang,
  selected,
  onChange,
}: {
  readonly sets: readonly SetOption[] | undefined
  readonly quickSets: SearchOptions["quickSets"] | undefined
  readonly counts: Readonly<Record<string, number>> | undefined
  readonly textLang: TextLang
  readonly selected: readonly string[]
  readonly onChange: (selected: string[]) => void
}) {
  const { t } = useTranslation()
  const sections = setSections(t, sets ?? []).map((section) => ({
    ...section,
    lists: section.lists.map((items) =>
      items.map((set) => ({
        code: set.code,
        label: setCaption(set, textLang).text,
        fullWidth: true,
      })),
    ),
  }))
  const toggleSet = (code: string) => {
    onChange(
      selected.includes(code)
        ? selected.filter((value) => value !== code)
        : [...selected, code].sort(),
    )
  }
  const recent = quickSets?.recent
  const promo = quickSets?.promo
  return (
    <FacetFilter
      label={t("filters.sets")}
      sections={sections}
      counts={counts}
      selected={selected}
      onChange={onChange}
      searchable
      selectAll
      quickOptions={
        <>
          {recent && (
            <Toggle
              pressed={selected.includes(recent.code)}
              disabled={!counts}
              label={t("quickSet.latestAccessible", { name: setLabel(recent.name, textLang).text })}
              title={setLabel(recent.name, textLang).text}
              onClick={() => {
                toggleSet(recent.code)
              }}
            >
              {t("quickSet.latest", { code: recent.publicCode ?? recent.code })}
            </Toggle>
          )}
          {promo && (
            <Toggle
              pressed={selected.includes(promo.code)}
              disabled={!counts}
              label={setCaption(promo, textLang).text}
              title={setLabel(promo.name, textLang).text}
              onClick={() => {
                toggleSet(promo.code)
              }}
            >
              {promo.publicCode ?? promo.code}
            </Toggle>
          )}
        </>
      }
    />
  )
}
