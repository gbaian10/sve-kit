import type { TFunction } from "i18next"

const MAX_EXCEPTIONS = 3

export function selectionSummary(
  t: TFunction,
  offered: readonly string[],
  selected: readonly string[],
  labelOf: (code: string) => string,
): string | undefined {
  if (offered.length === 0 || selected.some((code) => !offered.includes(code))) return undefined
  const ticked = new Set(selected)
  const missing = offered.filter((code) => !ticked.has(code))
  if (missing.length === 0) return t("filters.allSelected", { count: offered.length })
  return missing.length <= MAX_EXCEPTIONS && offered.length - missing.length > missing.length
    ? t("filters.allExcept", { names: missing.map(labelOf) })
    : undefined
}

export interface SelectionGroup {
  readonly key: string
  readonly title?: string | undefined
  readonly codes: readonly string[]
}

export interface SelectionPart {
  readonly key: string
  readonly label: string
  readonly codes: readonly string[]
}

/** The selection in order, with each fully selected titled group of two or more read as one part. */
export function selectionParts(
  t: TFunction,
  groups: readonly SelectionGroup[],
  selected: readonly string[],
  labelOf: (code: string) => string,
): SelectionPart[] {
  const whole = groups.flatMap((group) =>
    group.title !== undefined &&
    group.codes.length > 1 &&
    group.codes.every((code) => selected.includes(code))
      ? [{ ...group, title: group.title }]
      : [],
  )
  const parts: SelectionPart[] = []
  for (const code of selected) {
    const group = whole.find((item) => item.codes.includes(code))
    if (!group) parts.push({ key: code, label: labelOf(code), codes: [code] })
    else if (!parts.some((part) => part.key === `group:${group.key}`))
      parts.push({
        key: `group:${group.key}`,
        label: t("filters.wholeSection", { section: group.title }),
        codes: group.codes,
      })
  }
  return parts
}
