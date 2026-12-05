import { useEffect, useMemo, useState } from "react"

import { useRecentSummaries } from "../../app/snapshot"
import { useQuickBarClasses } from "../../components/search/useQuickBarClasses"
import { type CardSummary, type ImageIndex, mergeImageIndexes } from "../../data"
import {
  appScanModels,
  scanCardImage,
  type ScanModelsStatus,
  type ScanModelStore,
  type ScanPart,
  scanPartsFor,
  selectScanRecognizer,
} from "../../data/scan"
import { type DisplayedName, displayName, UI_TEXT_LANG } from "../../domain/nameDisplay"
import { toggleClass } from "../../domain/scan/class-pick"
import type { ScanRecognizer } from "../../domain/scan/manifest"
import type { ScanCard } from "../../domain/scan/search"
import type { Region } from "../../domain/search"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"
import { scanDownloadsFor, useScanDownloads } from "./downloads"

export const megabytes = (bytes: number) => (bytes / 1048576).toFixed(1)

/** Single and deck screens share one class pick for the page load. */
let pickedClasses: readonly string[] = []

export function useScanClassPick(): [readonly string[], (code: string) => void] {
  const [classes, setClasses] = useState(pickedClasses)
  const toggle = (code: string) => {
    const next = toggleClass(classes, code)
    pickedClasses = next
    setClasses(next)
  }
  return [classes, toggle]
}

export interface ScanClass {
  readonly code: string
  readonly label: string
}

/** The snapshot's classes in quick-bar order, named in the UI language; undefined while loading. */
export function useScanClasses(): readonly ScanClass[] | undefined {
  const prefs = usePrefs()
  return useQuickBarClasses(UI_TEXT_LANG[currentUiLanguage(prefs.uiLanguage)])
}

/** "Elf, Neutral" or "all classes", for hints. */
export function classSummary(
  picked: readonly string[],
  classes: readonly ScanClass[] | undefined,
  t: (key: "scan.allClasses" | "scan.listSeparator") => string,
): string {
  if (picked.length === 0) return t("scan.allClasses")
  return picked
    .map((code) => classes?.find((item) => item.code === code)?.label ?? code)
    .join(t("scan.listSeparator"))
}

export interface ScanResult {
  readonly card: ScanCard
  /** The site's summary of the printing's front, once the search index answered; none for other faces. */
  readonly summary: CardSummary | undefined
  readonly name: DisplayedName | undefined
  /** For a non-front face: its own image, since the summary describes the front. */
  readonly faceImage?: string
}

// The worker answers up to 20 cards per request; a deck photo can hold up to 60 different cards.
const CHUNK = 20

/** Resolves recognised cards to the site's summaries, names in the UI language and images. */
export function useScanResults(
  cards: readonly ScanCard[],
  edition: Region,
): { readonly results: readonly ScanResult[]; readonly images: ImageIndex | undefined } {
  const prefs = usePrefs()
  const uiLanguage = currentUiLanguage(prefs.uiLanguage)
  const numbers = useMemo(() => [...new Set(cards.map((card) => card.no))], [cards])
  const first = useRecentSummaries(numbers.slice(0, CHUNK), edition, "card-no")
  const second = useRecentSummaries(numbers.slice(CHUNK, 2 * CHUNK), edition, "card-no")
  const third = useRecentSummaries(numbers.slice(2 * CHUNK, 3 * CHUNK), edition, "card-no")
  const results = useMemo(() => {
    const byNumber = new Map<string, CardSummary>()
    for (const [offset, found] of [first, second, third].entries()) {
      if (found.phase !== "complete") continue
      found.recent?.forEach((item, at) => {
        const no = numbers[offset * CHUNK + at]
        if (item.summary && no !== undefined) byNumber.set(no, item.summary)
      })
    }
    return cards.map((card) => {
      // Summaries describe the front; another face shows its own image and printed name.
      if (card.face > 0)
        return {
          card,
          summary: undefined,
          name: undefined,
          faceImage: scanCardImage(card.imageId, card.face),
        }
      const summary = byNumber.get(card.no)
      return {
        card,
        summary,
        name: summary ? displayName(summary.name, uiLanguage, prefs.nameDisplay) : undefined,
      }
    })
  }, [cards, numbers, first, second, third, uiLanguage, prefs.nameDisplay])
  const images = useMemo(
    () => mergeImageIndexes([first.images, second.images, third.images]),
    [first.images, second.images, third.images],
  )
  return { results, images }
}

export interface ScanReadiness {
  /** Null while checking the device. */
  readonly status: ScanModelsStatus | null
  readonly recognizer: ScanRecognizer
  /** Models may be older, but the runtime must match this site's JavaScript. */
  readonly ready: boolean
  readonly missingBytes: number
  /** Downloaded / total bytes per part while downloading. */
  readonly progress: Partial<Record<ScanPart, readonly [number, number]>>
  readonly downloading: boolean
  readonly failed: boolean
  readonly download: () => void
}

export function useScanModelStatus(
  store: ScanModelStore,
  edition: Region,
  finished: number,
  changes = 0,
): ScanModelsStatus | null {
  const [checked, setChecked] = useState<{
    store: ScanModelStore
    edition: Region
    status: ScanModelsStatus
  } | null>(null)
  useEffect(() => {
    let active = true
    void store.status(edition).then((status) => {
      if (active) setChecked({ store, edition, status })
    })
    return () => {
      active = false
    }
  }, [store, edition, finished, changes])
  return checked?.store === store && checked.edition === edition ? checked.status : null
}

/** Whether the scanner can start on this device, and the in-place download when it cannot. */
export function useScanReadiness(edition: Region, store = appScanModels): ScanReadiness {
  const preferred = usePrefs().scanRecognizer
  const downloads = scanDownloadsFor(store)
  const { runs, finished } = useScanDownloads(downloads)
  const status = useScanModelStatus(store, edition, finished)
  const recognizer = selectScanRecognizer(status, preferred)
  const parts = scanPartsFor(recognizer)
  const missing = status
    ? parts.filter((part) =>
        part === "runtime-webgpu"
          ? status.parts[part].state !== "ready"
          : status.parts[part].state === "missing",
      )
    : []
  const ready = status !== null && missing.length === 0
  const progress: ScanReadiness["progress"] = {}
  for (const part of parts) {
    const run = runs[part]
    if (run?.state === "running") progress[part] = [run.got, run.total]
  }
  return {
    status,
    recognizer,
    ready,
    missingBytes: status
      ? missing.reduce((sum, part) => sum + status.parts[part].missingBytes, 0)
      : 0,
    progress,
    downloading: Object.keys(progress).length > 0,
    failed: parts.some((part) => runs[part]?.state === "failed"),
    download: () => void downloads.start(missing, edition),
  }
}
