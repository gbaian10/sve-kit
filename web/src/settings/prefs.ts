import { useSyncExternalStore } from "react"

import { SCAN_RECOGNIZERS, type ScanRecognizer } from "../domain/scan/manifest"
import { type Accent, isAccent, isThemePref, type ThemePref } from "../domain/theme"
import { isUiLanguage, type UiLanguage } from "../i18n/languages"
import {
  DEFAULT_LIST_VISIBILITY,
  isListWidths,
  LIST_COLUMNS,
  type ListColumn,
  type ListVisibility,
  type ListWidths,
  sanitizeListOrder,
  sanitizeListVisibility,
} from "./list-columns"

export const PREFS_KEY = "sve-kit:prefs"
export const PREFS_VERSION = 1

export const CARD_EDITIONS = ["jp", "en"] as const
type CardEdition = (typeof CARD_EDITIONS)[number]

export const TEXT_DISPLAYS = ["original", "translated", "both"] as const
type TextDisplay = (typeof TEXT_DISPLAYS)[number]
/** Flavor text and Q&A may also be hidden; a card name and the effect text always show. */
export const FIELD_DISPLAYS = ["none", ...TEXT_DISPLAYS] as const
export type FieldDisplay = (typeof FIELD_DISPLAYS)[number]

const GRID_DENSITIES = [2, 3] as const
type GridDensity = (typeof GRID_DENSITIES)[number]

const VIEW_MODES = ["grid", "table", "list"] as const
type ViewMode = (typeof VIEW_MODES)[number]

/** How a result opens its card: `auto` = side panel on desktop, modal elsewhere. */
export const CARD_OPEN_MODES = ["auto", "panel", "modal", "page"] as const
export type CardOpenMode = (typeof CARD_OPEN_MODES)[number]

/** Where the card drawer sits on the cards page at sidebar width: the filters take the other side. */
export const CARDS_LAYOUTS = ["cardLeft", "filterLeft"] as const
export type CardsLayout = (typeof CARDS_LAYOUTS)[number]

/** How far the mat's picture reaches: the two mats only, or the whole table between the side panels. */
export const BATTLE_MAT_REACHES = ["board", "table"] as const
export type BattleMatReach = (typeof BATTLE_MAT_REACHES)[number]

/**
 * The picture on the playing surface; the zones' printing lies on any of them. It is the player's
 * own choice, kept on this device and never sent to the other player. `card` is a card's art from
 * the snapshot and `upload` a picture of the player's own, kept on the device.
 */
export const BATTLE_MAT_LOOKS = [
  "night",
  "blue",
  "forest",
  "parchment",
  "plain",
  "card",
  "upload",
] as const

/**
 * How the player framed a picture for the mat: the frame's centre and width as shares of the
 * picture, the frame's shape (width over height), and the reach whose box had that shape then.
 */
export interface BattleMatFraming {
  readonly cx: number
  readonly cy: number
  readonly span: number
  readonly aspect: number
  readonly reach: BattleMatReach
}

/** A picture's size in its own pixels. */
export interface BattleMatSize {
  readonly w: number
  readonly h: number
}

/** How far a card's art or an uploaded picture may be blurred (px) and darkened (percent). */
export const BATTLE_MAT_BLUR_MAX = 5
export const BATTLE_MAT_DIM_MAX = 80
export type BattleMatLook = (typeof BATTLE_MAT_LOOKS)[number]

export interface Prefs {
  /** Feature preferences are interpreted by the modules that own them. */
  readonly extensions: Readonly<Record<string, unknown>>
  /** null = not chosen yet; the app detects it from the browser languages. */
  readonly uiLanguage: UiLanguage | null
  readonly cardEdition: CardEdition
  readonly scanRecognizer: ScanRecognizer
  readonly showOtherEdition: Readonly<Record<CardEdition, boolean>>
  readonly nameDisplay: TextDisplay
  readonly effectLanguage: TextDisplay
  readonly flavorDisplay: FieldDisplay
  readonly qaDisplay: FieldDisplay
  readonly infiniteScroll: boolean
  readonly preloadPrintings: boolean
  readonly preloadNeighbours: boolean
  readonly backgroundDownloads: boolean
  readonly symbolLabels: boolean
  readonly termEmphasis: boolean
  readonly showDigitalLinks: boolean
  /** Whether the card list's filter panel is expanded. */
  readonly filterPanelOpen: boolean
  readonly theme: ThemePref
  /** null = the theme's default accent. */
  readonly accent: Accent | null
  readonly gridDensity: GridDensity
  readonly viewMode: ViewMode
  readonly cardOpenMode: CardOpenMode
  readonly cardsLayout: CardsLayout
  /** The card drawer's width in px once the user has dragged it; null = the default clamp. */
  readonly drawerWidth: number | null
  readonly listWidths: ListWidths
  readonly listMobileWidths: ListWidths
  readonly listVisibility: ListVisibility
  readonly listOrder: readonly ListColumn[]
  readonly battleMatLook: BattleMatLook
  readonly battleMatReach: BattleMatReach
  /** The printing whose art the `card` look shows; null = the player's own leader. */
  readonly battleMatCard: string | null
  /** Where the player framed that card's art; null = the art as it comes, centred. */
  readonly battleMatCardFraming: BattleMatFraming | null
  /** 0 shows the picture as it is. */
  readonly battleMatBlur: number
  readonly battleMatDim: number
  /** The battle screen's info column keeps its card: resting on another card does not replace it. */
  readonly battleInfoPinned: boolean
}

export const DEFAULT_PREFS: Prefs = {
  extensions: {},
  uiLanguage: null,
  cardEdition: "jp",
  scanRecognizer: "rec-small",
  showOtherEdition: { jp: false, en: true },
  nameDisplay: "both",
  effectLanguage: "both",
  flavorDisplay: "both",
  qaDisplay: "both",
  infiniteScroll: true,
  preloadPrintings: false,
  preloadNeighbours: false,
  backgroundDownloads: true,
  symbolLabels: false,
  termEmphasis: true,
  showDigitalLinks: true,
  filterPanelOpen: false,
  theme: "system",
  accent: null,
  gridDensity: 2,
  viewMode: "grid",
  cardOpenMode: "auto",
  cardsLayout: "cardLeft",
  drawerWidth: null,
  listWidths: {},
  listMobileWidths: {},
  listVisibility: DEFAULT_LIST_VISIBILITY,
  listOrder: LIST_COLUMNS,
  battleMatLook: "night",
  battleMatReach: "table",
  battleMatCard: null,
  battleMatCardFraming: null,
  battleMatBlur: 0,
  battleMatDim: 60,
  battleInfoPinned: false,
}

function oneOf<T extends string | number>(values: readonly T[]): (value: unknown) => value is T {
  return (value): value is T => (values as readonly unknown[]).includes(value)
}

const isCardEdition = oneOf(CARD_EDITIONS)
const isTextDisplay = oneOf(TEXT_DISPLAYS)
const isFieldDisplay = oneOf(FIELD_DISPLAYS)
const isGridDensity = oneOf(GRID_DENSITIES)
const isViewMode = oneOf(VIEW_MODES)
const isCardOpenMode = oneOf(CARD_OPEN_MODES)
const isCardsLayout = oneOf(CARDS_LAYOUTS)
const isBattleMatLook = oneOf(BATTLE_MAT_LOOKS)
const isBattleMatReach = oneOf(BATTLE_MAT_REACHES)
const isBattleMatCard = (value: unknown): value is string | null =>
  value === null || (typeof value === "string" && value.length > 0 && value.length <= 200)
const isShare = (value: unknown): value is number =>
  typeof value === "number" && value >= 0 && value <= 1

/** A framing read back whole: anything else is no framing. */
export function isBattleMatFraming(value: unknown): value is BattleMatFraming {
  if (typeof value !== "object" || value === null) return false
  const { cx, cy, span, aspect, reach } = value as Partial<Record<keyof BattleMatFraming, unknown>>
  return (
    isShare(cx) &&
    isShare(cy) &&
    isShare(span) &&
    span > 0 &&
    typeof aspect === "number" &&
    Number.isFinite(aspect) &&
    aspect > 0 &&
    isBattleMatReach(reach)
  )
}

const isWholeUpTo =
  (max: number) =>
  (value: unknown): value is number =>
    Number.isInteger(value) && (value as number) >= 0 && (value as number) <= max
const isDrawerWidth = (value: unknown): value is number | null =>
  value === null ||
  (Number.isInteger(value) && (value as number) >= 600 && (value as number) <= 1200)
const isBoolean = (value: unknown): value is boolean => typeof value === "boolean"
const isNullableUiLanguage = (value: unknown): value is UiLanguage | null =>
  value === null || isUiLanguage(value)
const isNullableAccent = (value: unknown): value is Accent | null =>
  value === null || isAccent(value)
const isEditionSwitches = (value: unknown): value is Readonly<Record<CardEdition, boolean>> =>
  typeof value === "object" &&
  value !== null &&
  CARD_EDITIONS.every((edition) => isBoolean((value as Record<string, unknown>)[edition]))

type Sanitizers = { readonly [K in keyof Prefs]: (value: unknown) => Prefs[K] }

function withDefault<T>(guard: (value: unknown) => value is T, fallback: T): (value: unknown) => T {
  return (value) => (guard(value) ? value : fallback)
}

const sanitizers: Sanitizers = {
  uiLanguage: withDefault(isNullableUiLanguage, DEFAULT_PREFS.uiLanguage),
  cardEdition: withDefault(isCardEdition, DEFAULT_PREFS.cardEdition),
  scanRecognizer: withDefault(oneOf(SCAN_RECOGNIZERS), DEFAULT_PREFS.scanRecognizer),
  showOtherEdition: withDefault(isEditionSwitches, DEFAULT_PREFS.showOtherEdition),
  nameDisplay: withDefault(isTextDisplay, DEFAULT_PREFS.nameDisplay),
  effectLanguage: withDefault(isTextDisplay, DEFAULT_PREFS.effectLanguage),
  flavorDisplay: withDefault(isFieldDisplay, DEFAULT_PREFS.flavorDisplay),
  qaDisplay: withDefault(isFieldDisplay, DEFAULT_PREFS.qaDisplay),
  infiniteScroll: withDefault(isBoolean, DEFAULT_PREFS.infiniteScroll),
  preloadPrintings: withDefault(isBoolean, DEFAULT_PREFS.preloadPrintings),
  preloadNeighbours: withDefault(isBoolean, DEFAULT_PREFS.preloadNeighbours),
  backgroundDownloads: withDefault(isBoolean, DEFAULT_PREFS.backgroundDownloads),
  symbolLabels: withDefault(isBoolean, DEFAULT_PREFS.symbolLabels),
  termEmphasis: withDefault(isBoolean, DEFAULT_PREFS.termEmphasis),
  showDigitalLinks: withDefault(isBoolean, DEFAULT_PREFS.showDigitalLinks),
  filterPanelOpen: withDefault(isBoolean, DEFAULT_PREFS.filterPanelOpen),
  theme: withDefault(isThemePref, DEFAULT_PREFS.theme),
  accent: withDefault(isNullableAccent, DEFAULT_PREFS.accent),
  gridDensity: withDefault(isGridDensity, DEFAULT_PREFS.gridDensity),
  viewMode: withDefault(isViewMode, DEFAULT_PREFS.viewMode),
  cardOpenMode: withDefault(isCardOpenMode, DEFAULT_PREFS.cardOpenMode),
  cardsLayout: withDefault(isCardsLayout, DEFAULT_PREFS.cardsLayout),
  drawerWidth: withDefault(isDrawerWidth, DEFAULT_PREFS.drawerWidth),
  extensions: (value: unknown) =>
    typeof value === "object" && value !== null && !Array.isArray(value)
      ? (value as Prefs["extensions"])
      : DEFAULT_PREFS.extensions,
  listWidths: withDefault(isListWidths, DEFAULT_PREFS.listWidths),
  listMobileWidths: withDefault(isListWidths, DEFAULT_PREFS.listMobileWidths),
  listVisibility: sanitizeListVisibility,
  listOrder: sanitizeListOrder,
  battleMatLook: withDefault(isBattleMatLook, DEFAULT_PREFS.battleMatLook),
  battleMatCard: withDefault(isBattleMatCard, DEFAULT_PREFS.battleMatCard),
  battleMatCardFraming: withDefault(
    (value: unknown): value is BattleMatFraming | null =>
      value === null || isBattleMatFraming(value),
    DEFAULT_PREFS.battleMatCardFraming,
  ),
  battleMatBlur: withDefault(isWholeUpTo(BATTLE_MAT_BLUR_MAX), DEFAULT_PREFS.battleMatBlur),
  battleMatDim: withDefault(isWholeUpTo(BATTLE_MAT_DIM_MAX), DEFAULT_PREFS.battleMatDim),
  battleMatReach: withDefault(isBattleMatReach, DEFAULT_PREFS.battleMatReach),
  battleInfoPinned: withDefault(isBoolean, DEFAULT_PREFS.battleInfoPinned),
}

export function sanitize(raw: unknown): Prefs {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return DEFAULT_PREFS
  const record = raw as Record<string, unknown>
  if (record["v"] !== PREFS_VERSION) return DEFAULT_PREFS
  // Flavor and Q&A used to follow the effect text, and flavor had its own on/off switch; a stored
  // choice from before the split carries over once, and the next write drops the old keys.
  const carried: Record<string, unknown> = {
    flavorDisplay: record["showFlavorText"] === false ? "none" : record["effectLanguage"],
    qaDisplay: record["effectLanguage"],
    ...record,
  }
  const prefs: Record<string, unknown> = {}
  for (const key of Object.keys(DEFAULT_PREFS) as (keyof Prefs)[]) {
    prefs[key] = sanitizers[key](carried[key])
  }
  return prefs as unknown as Prefs
}

export type StorageSource = Storage | (() => Storage) | undefined

// Even reading `localStorage` can throw (opaque origins, blocked site data), so resolve it inside try.
export function resolveStorage(source: StorageSource): Storage {
  if (source === undefined) return localStorage
  return typeof source === "function" ? source() : source
}

// Trust only this build's version, as theme-boot.js does; DEFAULT_PREFS excludes removed fields.
/** Never throws; every field falls back to its default on its own. */
export function readPrefs(source?: StorageSource): Prefs {
  try {
    const storage = resolveStorage(source)
    const raw = storage.getItem(PREFS_KEY)
    if (raw !== null) return sanitize(JSON.parse(raw))
    return DEFAULT_PREFS
  } catch {
    return DEFAULT_PREFS
  }
}

export function writePrefs(prefs: Prefs, source?: StorageSource): boolean {
  try {
    resolveStorage(source).setItem(PREFS_KEY, JSON.stringify({ v: PREFS_VERSION, ...prefs }))
    return true
  } catch {
    return false
  }
}

interface PrefsStore {
  readonly get: () => Prefs
  /** Applies the patch in memory first, so the UI follows even when persisting fails. */
  readonly set: (patch: Partial<Prefs>) => boolean
  readonly subscribe: (listener: () => void) => () => void
  /** Re-reads storage (another tab wrote it, or a test cleared it) and notifies subscribers. */
  readonly reload: () => void
}

export function createPrefsStore(source?: StorageSource): PrefsStore {
  let current = readPrefs(source)
  const listeners = new Set<() => void>()
  return {
    get: () => current,
    set: (patch) => {
      current = { ...current, ...patch }
      for (const listener of listeners) listener()
      return writePrefs(current, source)
    },
    subscribe: (listener) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    reload: () => {
      current = readPrefs(source)
      for (const listener of listeners) listener()
    },
  }
}

export const prefsStore: PrefsStore = createPrefsStore()

export function usePrefs(): Prefs {
  return useSyncExternalStore(prefsStore.subscribe, prefsStore.get, prefsStore.get)
}

export function showsOtherEdition(prefs: Prefs, edition: CardEdition): boolean {
  return prefs.showOtherEdition[edition]
}

/** The one value all four text fields share, or "custom" when they differ or one is hidden. */
export function cardTranslation(prefs: Prefs): TextDisplay | "custom" {
  const shared = prefs.nameDisplay
  return [prefs.effectLanguage, prefs.flavorDisplay, prefs.qaDisplay].every(
    (value) => value === shared,
  )
    ? shared
    : "custom"
}

export function cardTranslationPatch(value: TextDisplay): Partial<Prefs> {
  return { nameDisplay: value, effectLanguage: value, flavorDisplay: value, qaDisplay: value }
}
