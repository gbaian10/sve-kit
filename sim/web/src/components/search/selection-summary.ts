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
