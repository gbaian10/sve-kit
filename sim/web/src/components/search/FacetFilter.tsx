import { type ReactNode, useId, useState } from "react"
import { useTranslation } from "react-i18next"

import { normalizeText } from "../../domain/normalize"
import { FilterDropdown } from "./FilterDropdown"
import { selectionSummary } from "./selection-summary"

interface FacetOption {
  readonly code: string
  readonly label: string
  readonly fullWidth?: boolean
}

export function FacetCheckbox({
  label,
  content,
  checked,
  indeterminate = false,
  count,
  onChange,
}: {
  readonly label: string
  /** The visual (a badge image) shown in place of the label text; the label stays the name. */
  readonly content?: ReactNode
  readonly checked: boolean
  /** Some of what the row stands for is selected: shown as a dash, announced as mixed. */
  readonly indeterminate?: boolean
  readonly count: number
  readonly onChange: () => void
}) {
  const countId = useId()
  return (
    <label className="flex min-h-11 cursor-pointer items-center gap-2 px-2 text-13 hover:bg-surface-2">
      <input
        type="checkbox"
        checked={checked}
        ref={(input) => {
          if (input) input.indeterminate = indeterminate && !checked
        }}
        aria-checked={indeterminate && !checked ? "mixed" : checked}
        aria-label={label}
        aria-describedby={countId}
        onChange={onChange}
        className="size-4 shrink-0 accent-accent"
      />
      <span className="flex min-w-0 flex-1 items-center">{content ?? label}</span>
      <span id={countId} className="ml-auto shrink-0 text-text-3 tabular-nums">
        {count}
      </span>
    </label>
  )
}

/** A dropdown checklist of flat values (the set filter); values with sub-values use FacetChips. */
export function FacetFilter({
  label,
  groups,
  counts,
  selected,
  onChange,
  searchable = false,
  quickOptions,
  pinned,
  isChecked,
  onToggle,
  labelOf,
  selectAll = false,
}: {
  readonly label: string
  readonly groups: readonly (readonly FacetOption[])[]
  readonly counts: Readonly<Record<string, number>> | undefined
  readonly selected: readonly string[]
  readonly onChange: (selected: string[]) => void
  /** Adds a text box that narrows the list by label (for long lists such as traits). */
  readonly searchable?: boolean
  readonly quickOptions?: ReactNode
  /** Summary rows above the list; the search box never narrows them. */
  readonly pinned?: ReactNode
  /** Overrides how a list row reads as selected, for selections that stand for many values. */
  readonly isChecked?: (code: string) => boolean
  readonly onToggle?: (code: string) => void
  /** Names a selected token the list does not carry (a reserved choice) in the closed summary. */
  readonly labelOf?: (code: string) => string | undefined
  readonly selectAll?: boolean
}) {
  const { t } = useTranslation()
  const [filter, setFilter] = useState("")
  const searchId = useId()
  const toggle = (code: string) => {
    onChange(
      selected.includes(code)
        ? selected.filter((value) => value !== code)
        : [...selected, code].sort(),
    )
  }
  // Matching folds width and case like the search bar, so katakana and Latin both narrow by prefix
  // or any inner run; a selected value always stays listed so it can be cleared.
  const needle = normalizeText(filter)
  const matches = (item: FacetOption) => normalizeText(item.label).includes(needle)
  const shown = groups
    .map((items) =>
      items.filter((item) => needle === "" || selected.includes(item.code) || matches(item)),
    )
    .filter((items) => items.length > 0)
  const nothingMatches = needle !== "" && !groups.some((items) => items.some(matches))
  const options = groups.flat()
  // Bulk actions skip selected nonmatches, which stay visible for individual removal.
  const targets = selectAll
    ? options.filter((item) => needle === "" || matches(item)).map((item) => item.code)
    : []
  const targetsSelected = targets.length > 0 && targets.every((code) => selected.includes(code))
  const nameOf = (code: string) =>
    options.find((item) => item.code === code)?.label ?? labelOf?.(code) ?? code
  const compactSummary = selectAll
    ? selectionSummary(
        t,
        options.map((item) => item.code),
        selected,
        nameOf,
      )
    : undefined
  const summary =
    compactSummary ?? (selected.length > 0 ? selected.map(nameOf).join("、") : t("rarityBadge.all"))
  const selectAllButton = selectAll && (
    <button
      type="button"
      disabled={!counts || targets.length === 0}
      onClick={() => {
        if (!targetsSelected) {
          onChange((needle === "" ? targets : [...new Set([...selected, ...targets])]).toSorted())
          return
        }
        onChange(needle === "" ? [] : selected.filter((code) => !targets.includes(code)))
      }}
      className="min-h-11 min-w-11 shrink-0 rounded-control border border-border bg-surface-1 px-2.5 text-13 font-semibold whitespace-nowrap text-text-2 hover:bg-surface-2 disabled:cursor-not-allowed disabled:text-text-3"
    >
      {needle === ""
        ? t(targetsSelected ? "filters.deselectAll" : "filters.selectAll")
        : t(targetsSelected ? "filters.deselectMatches" : "filters.selectMatches")}
    </button>
  )
  return (
    <FilterDropdown
      label={label}
      disabled={!counts}
      selectedCount={selected.length}
      summary={summary}
      onClear={() => {
        onChange([])
      }}
    >
      {quickOptions && (
        <div className="mb-3 flex flex-wrap gap-2 border-b border-border pb-3">{quickOptions}</div>
      )}
      {(searchable || selectAllButton) && (
        <div className="mb-2 flex gap-2">
          {searchable && (
            <input
              id={searchId}
              type="search"
              value={filter}
              disabled={!counts}
              aria-label={t("filters.searchIn", { label })}
              placeholder={t("filters.searchIn", { label })}
              autoComplete="off"
              onChange={(event) => {
                setFilter(event.target.value)
              }}
              className="min-h-9 min-w-0 flex-1 rounded-control border border-border bg-surface-1 px-2 text-13 text-text-1 placeholder:text-text-3"
            />
          )}
          {selectAllButton}
        </div>
      )}
      <fieldset disabled={!counts}>
        <legend className="sr-only">{label}</legend>
        {pinned}
        {searchable && nothingMatches && (
          <p className="px-2 py-2 text-13 text-text-3">{t("filters.noMatch")}</p>
        )}
        {shown.map((items, index) => (
          <div key={items.at(0)?.code ?? index}>
            {index > 0 && (
              <hr className="my-2 border-0 border-t border-dashed border-border-strong" />
            )}
            <ul className="grid grid-cols-2 gap-x-4">
              {items.map((item) => (
                <li key={item.code} className={item.fullWidth ? "col-span-2" : undefined}>
                  <FacetCheckbox
                    label={item.label}
                    count={counts?.[item.code] ?? 0}
                    checked={isChecked ? isChecked(item.code) : selected.includes(item.code)}
                    onChange={() => {
                      if (onToggle) onToggle(item.code)
                      else toggle(item.code)
                    }}
                  />
                </li>
              ))}
            </ul>
          </div>
        ))}
      </fieldset>
    </FilterDropdown>
  )
}
