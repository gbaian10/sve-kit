import { type ReactNode, useId, useState } from "react"
import { useTranslation } from "react-i18next"

import { normalizeText } from "../../domain/normalize"
import { cn } from "../ui/cn"
import { FilterDropdown } from "./FilterDropdown"
import { selectionParts, selectionSummary } from "./selection-summary"

interface FacetOption {
  readonly code: string
  readonly label: string
  readonly fullWidth?: boolean
}

export interface FacetSection {
  readonly key: string
  /** A heading above the section; with `selectAll` it also gets a button for just this section. */
  readonly title?: string | undefined
  /** Lists inside the section, each after a light rule. */
  readonly lists: readonly (readonly FacetOption[])[]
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
  sections,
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
  readonly sections: readonly FacetSection[]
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
  const shown = sections
    .map((section) => ({
      ...section,
      lists: section.lists
        .map((items) =>
          items.filter((item) => needle === "" || selected.includes(item.code) || matches(item)),
        )
        .filter((items) => items.length > 0),
    }))
    .filter((section) => section.lists.length > 0)
  const options = sections.flatMap((section) => section.lists.flat())
  const nothingMatches = needle !== "" && !options.some(matches)
  // Bulk actions skip selected nonmatches, which stay visible for individual removal.
  const targetsIn = (items: readonly FacetOption[]) =>
    selectAll ? items.filter((item) => needle === "" || matches(item)).map((item) => item.code) : []
  const allTicked = (targets: readonly string[]) =>
    targets.length > 0 && targets.every((code) => selected.includes(code))
  const addOrRemove = (targets: readonly string[]) => {
    onChange(
      allTicked(targets)
        ? selected.filter((code) => !targets.includes(code))
        : [...new Set([...selected, ...targets])].toSorted(),
    )
  }
  const targets = targetsIn(options)
  const targetsSelected = allTicked(targets)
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
  const parts = selectionParts(
    t,
    sections.map((section) => ({
      key: section.key,
      title: section.title,
      codes: section.lists.flat().map((item) => item.code),
    })),
    selected,
    nameOf,
  )
  const summary =
    compactSummary ??
    (parts.length > 0 ? parts.map((part) => part.label).join("、") : t("rarityBadge.all"))
  const bulkButtonClass =
    "min-h-11 min-w-11 shrink-0 rounded-control border border-border bg-surface-1 px-2.5 text-13 font-semibold whitespace-nowrap text-text-2 hover:bg-surface-2 disabled:cursor-not-allowed disabled:text-text-3"
  const selectAllButton = selectAll && (
    <button
      type="button"
      disabled={!counts || targets.length === 0}
      onClick={() => {
        // Without a search the whole list is the target, so stale codes go too.
        if (needle === "") onChange(targetsSelected ? [] : targets.toSorted())
        else addOrRemove(targets)
      }}
      className={bulkButtonClass}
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
        {shown.map((section, index) => (
          <FacetSectionView
            key={section.key}
            section={section}
            separated={index > 0}
            size={
              sections.find((item) => item.key === section.key)?.lists.flat().length ??
              section.lists.flat().length
            }
            bulk={
              selectAll && section.title !== undefined
                ? {
                    targets: targetsIn(section.lists.flat()),
                    selected,
                    onToggle: addOrRemove,
                  }
                : undefined
            }
            renderItem={(item) => (
              <FacetCheckbox
                label={item.label}
                count={counts?.[item.code] ?? 0}
                checked={isChecked ? isChecked(item.code) : selected.includes(item.code)}
                onChange={() => {
                  if (onToggle) onToggle(item.code)
                  else toggle(item.code)
                }}
              />
            )}
          />
        ))}
      </fieldset>
    </FilterDropdown>
  )
}

function FacetSectionView({
  section,
  separated,
  size,
  bulk,
  renderItem,
}: {
  readonly section: FacetSection
  readonly separated: boolean
  /** How many options the section holds, searched or not. */
  readonly size: number
  readonly bulk:
    | {
        readonly targets: readonly string[]
        readonly selected: readonly string[]
        readonly onToggle: (targets: readonly string[]) => void
      }
    | undefined
  readonly renderItem: (item: FacetOption) => ReactNode
}) {
  const { t } = useTranslation()
  const headingId = useId()
  const ticked = bulk ? bulk.targets.filter((code) => bulk.selected.includes(code)).length : 0
  const all = bulk !== undefined && ticked > 0 && ticked === bulk.targets.length
  const some = ticked > 0 && !all
  const titled = section.title !== undefined
  // A partly selected section shows a muted tick (not the usual dash) and is announced as mixed.
  const toggle = bulk && (
    <input
      type="checkbox"
      checked={all || some}
      aria-checked={some ? "mixed" : all}
      disabled={bulk.targets.length === 0}
      aria-label={t("filters.sectionAction", {
        action: t("filters.selectSection"),
        section: section.title ?? "",
      })}
      onChange={() => {
        bulk.onToggle(bulk.targets)
      }}
      className={cn("size-4 shrink-0", some ? "accent-text-3" : "accent-accent")}
    />
  )
  const sizeTitle = t("filters.sectionSize", { count: size })
  // The heading sticks to the top of the scrolling panel while its section is in view, so long lists
  // keep their section name visible. Its backdrop covers the panel's padding (p-3) with side shadows
  // rather than negative margins, which would widen the layout. The pill's hit area grows 4px up and down.
  const heading = (
    <div className="sticky -top-3 z-10 flex min-h-9 items-center bg-surface-1 shadow-[-12px_0_var(--color-surface-1),12px_0_var(--color-surface-1)]">
      <label
        className={cn(
          "relative inline-flex h-7 max-w-full items-center gap-1.5 rounded-pill border border-border-strong bg-surface-2 pr-2.5 pl-2 text-12 font-bold tracking-wide text-text-2",
          "before:absolute before:inset-x-0 before:-inset-y-1 before:content-['']",
          toggle && "cursor-pointer hover:bg-surface-3",
        )}
      >
        {toggle}
        <span id={headingId} className="min-w-0 truncate">
          {section.title}
        </span>
        <span title={sizeTitle} className="font-semibold text-text-3 tabular-nums">
          {size}
        </span>
      </label>
    </div>
  )
  return (
    <div
      role={titled ? "group" : undefined}
      aria-labelledby={titled ? headingId : undefined}
      className={cn(titled && separated && "mt-2")}
    >
      {!titled && separated && (
        <hr className="my-2 border-0 border-t border-dashed border-border-strong" />
      )}
      {titled && heading}
      {/* The guide line under the heading's checkbox marks the rows as the section's members. */}
      <div className={cn(titled && "mt-1 ml-4 border-l border-border-strong")}>
        {section.lists.map((items, index) => (
          <div key={items.at(0)?.code ?? index}>
            {index > 0 && (
              <hr className="mx-2 my-1 border-0 border-t border-dashed border-border" />
            )}
            <ul className="grid grid-cols-2 gap-x-4">
              {items.map((item) => (
                <li key={item.code} className={item.fullWidth ? "col-span-2" : undefined}>
                  {renderItem(item)}
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </div>
  )
}
