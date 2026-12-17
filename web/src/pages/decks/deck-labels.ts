import { useCallback, useMemo } from "react"
import { useTranslation } from "react-i18next"

import { useCardSnapshot, useRouteEdition, useSetOptions } from "../../app/snapshot"
import { quickBarClasses } from "../../domain/classes"
import type { DeckBasis } from "../../domain/deck/types"
import { UI_TEXT_LANG } from "../../domain/nameDisplay"
import { NEUTRAL_CLASS } from "../../domain/query/model"
import type { Region } from "../../domain/search"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"
import type { AdditionBlock } from "./deck-editor"
import { titleLabel, type TitleOption, titleOptions } from "./deck-titles"

export interface ClassOption {
  readonly code: string
  readonly label: string
}

/** The names a deck's basis is shown with: the six classes plus neutral, and the titles. */
export function useDeckLabels(): {
  readonly classOptions: readonly ClassOption[] | undefined
  /** The search that brings the class names failed; `basisLabel` then shows a class's code. */
  readonly classOptionsFailed: boolean
  readonly titles: readonly TitleOption[] | undefined
  /** The edition `titles` belong to (the page's edition). */
  readonly titlesEdition: Region
  readonly titleName: (code: string) => string
  readonly basisLabel: (basis: DeckBasis) => string
} {
  const { t } = useTranslation()
  const prefs = usePrefs()
  const textLang = UI_TEXT_LANG[currentUiLanguage(prefs.uiLanguage)]
  const { classes, result } = useSetOptions()
  const { client, catalog } = useCardSnapshot()
  const edition = useRouteEdition()
  // After an edition change the previous region's catalog stays until the new one has loaded.
  const loadedRegion = client.snapshot()?.region
  const current =
    catalog && (loadedRegion === undefined || loadedRegion === edition) ? catalog : null
  const classOptions = useMemo(
    () =>
      classes &&
      quickBarClasses(classes.map((item) => item.code)).map((code) => {
        const option = classes.find((item) => item.code === code)
        return {
          code,
          label:
            code === NEUTRAL_CLASS
              ? t("search.neutral")
              : (option?.name.translations[textLang] ?? option?.name.original.text ?? code),
        }
      }),
    [classes, textLang, t],
  )
  const titles = useMemo(
    () => (current ? titleOptions(current, edition) : undefined),
    [current, edition],
  )
  const titleName = useCallback(
    (code: string) => (catalog ? titleLabel(catalog, code, textLang) : code),
    [catalog, textLang],
  )
  const basisLabel = useCallback(
    (basis: DeckBasis) =>
      basis.kind === "class"
        ? (classOptions?.find((option) => option.code === basis.classCode)?.label ??
          (basis.classCode === NEUTRAL_CLASS ? t("search.neutral") : basis.classCode))
        : t("decks.basis.titleNamed", { title: titleName(basis.titleCode) }),
    [classOptions, t, titleName],
  )
  return {
    classOptions,
    classOptionsFailed: classes === undefined && result.phase === "error",
    titles,
    titlesEdition: edition,
    titleName,
    basisLabel,
  }
}

export function useProblemText() {
  const { t } = useTranslation()
  const { basisLabel, titleName } = useDeckLabels()
  return useCallback(
    (problem: AdditionBlock, prospective = false): string => {
      if (typeof problem === "string") {
        if (problem === "notAllowedHint") return t("decks.cell.notAllowedHint")
        if (problem === "leaderAlreadySet") return t("decks.side.leaderAlreadySet")
        return t(`decks.${problem}`)
      }
      const values: Record<string, string | number> = { ...problem.values }
      for (const key of ["cardClass", "deckClass", "leaderClass"]) {
        const code = values[key]
        if (typeof code === "string") values[key] = basisLabel({ kind: "class", classCode: code })
      }
      if (typeof values["title"] === "string") values["title"] = titleName(values["title"])
      if (values["section"] === "main" || values["section"] === "evolve")
        values["section"] = t(`decks.section.${values["section"]}`)
      if (prospective && problem.kind === "sameNameOver")
        return t("decks.sameNameBlocked", { ...values, defaultValue: problem.kind })
      // The default value selects the overload that takes each problem's interpolation values.
      return t(`decks.problems.${problem.kind}`, { ...values, defaultValue: problem.kind })
    },
    [t, basisLabel, titleName],
  )
}
