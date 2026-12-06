import {
  type ReactNode,
  type RefObject,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react"
import { useTranslation } from "react-i18next"
import { useLocation, useNavigate, useSearchParams } from "react-router"

import {
  CARD_PARAM,
  cardParamOf,
  type CardPresentation,
  DRAWER_ON_LEFT_VAR,
  DRAWER_ON_RIGHT_VAR,
  DRAWER_WIDTH_VAR,
  effectiveDrawerWidth,
  parseCardParam,
  useCardPresentation,
  useViewportWidth,
  withoutCardParam,
} from "../../app/card-overlay"
import { useDrawerSide } from "../../app/cards-layout"
import { useDialogHistory } from "../../app/dialog-history"
import {
  type CardEntryState,
  type ListEntryState,
  newListId,
  type OverlayEntryState,
  routeState,
} from "../../app/listEntryState"
import { useRouteEdition } from "../../app/snapshot"
import { cn } from "../../components/ui/cn"
import { Dialog } from "../../components/ui/Dialog"
import type { CardRouteInput, CardSummary } from "../../data"
import { printingPath } from "../../domain/cardRoute"
import type { QueryState } from "../../domain/query/model"
import { usePrefs } from "../../settings"
import type { CardFrame, OverlayLinkTarget } from "../card/CardPage"
import { CardReportDialog, type CardReportDraft } from "../card/CardReport"
import { routeInput } from "../card/useCardContent"
import { CardOverlayContent } from "./CardOverlayContent"
import { DrawerHandle } from "./DrawerHandle"
import { followCell, resultCell } from "./follow-cell"

export interface CardOverlayArgs {
  readonly entry: ListEntryState
  /** The list's search string without the card, which previous/next walk. */
  readonly background: string
  readonly pages: number
  /** What one result cell stands for; decides which cell another printing of the card belongs to. */
  readonly unit: QueryState["unit"]
  /** The loaded result cells, so the open card finds its cell again after the unit changes. */
  readonly cells: readonly { readonly key: string; readonly summary: CardSummary }[]
  readonly listScroll: RefObject<{ readonly top: number; readonly left: number }>
  readonly root: RefObject<HTMLElement | null>
  /** The closed card's cell is back in place and focused; the list flashes it. */
  readonly onReturned: (key: string) => void
  /** What the bottom bar's deck slot shows for the open card (the deck builder's stepper). */
  readonly deckAction?: (summary: CardSummary | undefined) => ReactNode
  /** Overrides the preferred presentation (the deck builder opens cards in the centre). */
  readonly presentation?: CardPresentation
}

export interface CardOverlay {
  readonly presentation: CardPresentation
  /** Whether a card is shown beside or over the results. */
  readonly open: boolean
  /** The result cell whose card is open, when the list knows it. */
  readonly selected: string | undefined
  /**
   * Returns false for pages so the caller navigates; suggestions supply their own background
   * list so both Back and previous/next follow the typed text.
   */
  readonly openInPlace: (
    summary: CardSummary,
    key: string,
    suggested?: { readonly search: string; readonly list: ListEntryState },
  ) => boolean
  readonly close: () => void
  /** The drawer at its configured app-frame edge, kept while it slides out; null otherwise. */
  readonly drawer: ReactNode
  /** The card and report dialogs, kept mounted so they can hand focus back on close. */
  readonly modal: ReactNode
}

// A column at one edge of the app frame; the frame pads that side by the drawer width while it is
// open, so the results reflow instead of being covered.
const DRAWER_CLASS =
  "fixed inset-y-0 z-40 flex border-border bg-surface-1 shadow-lg outline-none transition-transform duration-200 ease-out motion-reduce:transition-none"
const DRAWER_SIDE_CLASS = {
  left: "left-0 border-r starting:-translate-x-full data-[state=closing]:-translate-x-full",
  right: "right-0 border-l starting:translate-x-full data-[state=closing]:translate-x-full",
} as const
const EXIT_MS = 200
// A layout that never settles gives up restoring the exact position and keeps the cell in view.
const RESTORE_LIMIT_MS = 1500
const STABLE_FRAMES = 3

/**
 * The cell the open card belongs to in the current results: its stored key while that key is
 * listed, otherwise the cell with the same identity under the current unit (another printing of
 * the card when cells are cards; the printing itself when cells are printings or arts).
 */
function currentKey(
  stored: string | undefined,
  route: OverlayEntryState["route"],
  unit: QueryState["unit"],
  cells: CardOverlayArgs["cells"],
): string | undefined {
  if (cells.length === 0) return stored
  if (stored !== undefined && cells.some((cell) => cell.key === stored)) return stored
  if (!route) return undefined
  const byPrinting = cells.find((cell) => cell.summary.printingId === route.printingId)
  const byCard = cells.find((cell) => cell.summary.cardId === route.cardId)
  return (unit === "card" ? (byCard ?? byPrinting) : byPrinting)?.key
}

/**
 * The card a list shows beside (drawer) or over (modal) its results: `?card=` names it, the list's
 * history entry keeps what the opening cell knew (`overlay`), and the preference decides the frame.
 */
export function useCardOverlay({
  entry,
  background,
  pages,
  unit,
  cells,
  listScroll,
  root,
  onReturned,
  deckAction,
  presentation: presentationOverride,
}: CardOverlayArgs): CardOverlay {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  const [params] = useSearchParams()
  const edition = useRouteEdition()
  const preferred = useCardPresentation()
  // Opening a replacement card modal during resize would put it above the report.
  const [report, setReport] = useState<{
    draft: CardReportDraft
    presentation: CardPresentation
  } | null>(null)
  const presentation = report?.presentation ?? presentationOverride ?? preferred
  const closeReport = useDialogHistory("card-report", report !== null, () => {
    setReport(null)
  })
  const side = useDrawerSide()
  const { drawerWidth } = usePrefs()
  const viewportWidth = useViewportWidth()
  const width = effectiveDrawerWidth(drawerWidth, viewportWidth)
  const param = params.get(CARD_PARAM)
  const overlay = entry.overlay
  const open = param !== null && presentation !== "page"
  const drawerOpen = open && presentation === "panel"

  // The drawer slides out before it unmounts, still showing the card it had.
  const [wasDrawerOpen, setWasDrawerOpen] = useState(drawerOpen)
  const [closing, setClosing] = useState(false)
  if (drawerOpen !== wasDrawerOpen) {
    setWasDrawerOpen(drawerOpen)
    setClosing(!drawerOpen)
  }
  // The history entry beneath the drawer lacks its route hint. Keep the hinted input
  // until the exit animation ends so a close cannot start an unhinted card lookup.
  const routeKey = JSON.stringify(overlay?.route ?? null)
  const [shown, setShown] = useState({ param, routeKey, edition })
  if (open && (param !== shown.param || routeKey !== shown.routeKey || edition !== shown.edition))
    setShown({ param, routeKey, edition })
  useEffect(() => {
    if (!closing) return
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches
    const timer = setTimeout(
      () => {
        setClosing(false)
      },
      reduced ? 0 : EXIT_MS,
    )
    return () => {
      clearTimeout(timer)
    }
  }, [closing])
  const drawerShown = drawerOpen || closing
  const contentParam = open ? param : shown.param
  const contentEdition = open ? edition : shown.edition
  const target = useMemo(() => parseCardParam(contentParam), [contentParam])

  // Set the frame's padding before paint so it reflows together with the filter sidebar.
  useLayoutEffect(() => {
    if (!drawerOpen) return
    const style = document.documentElement.style
    style.setProperty(DRAWER_WIDTH_VAR, `${String(width)}px`)
    style.setProperty(DRAWER_ON_LEFT_VAR, side === "left" ? "1" : "0")
    style.setProperty(DRAWER_ON_RIGHT_VAR, side === "right" ? "1" : "0")
    return () => {
      style.removeProperty(DRAWER_WIDTH_VAR)
      style.removeProperty(DRAWER_ON_LEFT_VAR)
      style.removeProperty(DRAWER_ON_RIGHT_VAR)
    }
  }, [drawerOpen, width, side])

  // The preference says "page" (or changed to it while open): the card URL becomes the page.
  useEffect(() => {
    if (param === null || presentation !== "page") return
    const page = parseCardParam(param)
    if (!page) return
    const path =
      page.namespace === "provisional"
        ? printingPath({ cardNo: "", cardNoState: "provisional", intId: Number(page.key) })
        : printingPath({ cardNo: page.key })
    const state: CardEntryState | null = overlay?.resultKey
      ? {
          background,
          source: overlay.source ?? "results",
          pages,
          resultKey: overlay.resultKey,
          ...(overlay.route ? { route: overlay.route } : {}),
        }
      : null
    void navigate(path, { replace: true, state })
  }, [param, presentation, overlay, background, pages, navigate])

  // The cell a click opened is already where the reader looks; the list follows other changes.
  const clicked = useRef<string | undefined>(undefined)
  const openInPlace = (
    summary: CardSummary,
    key: string,
    suggested?: { readonly search: string; readonly list: ListEntryState },
  ) => {
    if (presentation === "page") return false
    const search = suggested?.search ?? location.search
    const next = new URLSearchParams(search)
    // A changed suggestion background starts a list entry; the same background only swaps cards.
    const sameList = suggested === undefined || search === withoutCardParam(location.search)
    const alreadyOpen = sameList && param !== null
    next.set(CARD_PARAM, cardParamOf(summary))
    const { overlay: previous, ...list } = sameList ? entry : suggested.list
    const openedPages = sameList ? pages : (suggested.list.pages ?? 1)
    const top = resultCell(root.current, key)?.getBoundingClientRect().top
    clicked.current = key
    // A page preference can replace the card's entry, so its opener belongs to the list below it.
    const listId = alreadyOpen ? previous?.listId : (list.listId ?? newListId())
    if (!alreadyOpen)
      void navigate(
        { pathname: location.pathname, search },
        {
          replace: true,
          preventScrollReset: true,
          state: {
            ...list,
            listId,
            anchor: key,
            pages: openedPages,
            listScroll: listScroll.current,
            scrollY: window.scrollY,
          },
        },
      )
    const state: ListEntryState = {
      ...list,
      anchor: key,
      pages: openedPages,
      listScroll: listScroll.current,
      scrollY: window.scrollY,
      overlay: {
        resultKey: key,
        ...(suggested ? { source: "suggest" as const } : {}),
        ...routeState(summary),
        pushed: alreadyOpen ? (previous?.pushed ?? false) : true,
        ...(alreadyOpen && previous?.depth !== undefined ? { depth: previous.depth } : {}),
        ...(listId === undefined ? {} : { listId }),
        opener: key,
        ...(summary.route ? { openerRoute: routeState(summary).route } : {}),
        ...(top === undefined ? {} : { openerTop: Math.round(top) }),
      },
    }
    void navigate(
      { pathname: location.pathname, search: `?${next.toString()}` },
      { replace: alreadyOpen, preventScrollReset: true, state },
    )
    return true
  }

  const close = () => {
    if (overlay?.pushed) {
      void navigate(-(overlay.depth ?? 1))
      return
    }
    const { overlay: _closed, ...list } = entry
    void navigate(
      { pathname: location.pathname, search: withoutCardParam(location.search) },
      { replace: true, preventScrollReset: true, state: list },
    )
  }

  // Return focus to the opening cell before adjusting its scroll position.
  const drawerRef = useRef<HTMLElement>(null)
  const returned = useEffectEvent(onReturned)
  const opened = useRef<{
    opener: string
    top: number | undefined
    listTop: number | undefined
    windowTop: number | undefined
  } | null>(null)
  // The cell the shown card was found in when its own key names none (another printing of an art
  // cell, say); it belongs to the card shown, so it lapses once another card is.
  const [placed, setPlaced] = useState<{ readonly param: string; readonly key: string } | null>(
    null,
  )
  const resultKey = placed !== null && placed.param === param ? placed.key : overlay?.resultKey
  const selected = open ? currentKey(resultKey, overlay?.route, unit, cells) : undefined
  // The opening cell keeps its own identity: previous/next and printing links change the shown
  // card, not where focus returns to.
  const opener = open
    ? (currentKey(
        overlay?.opener ?? overlay?.resultKey,
        overlay?.openerRoute ?? overlay?.route,
        unit,
        cells,
      ) ?? "")
    : undefined
  const openerTop = overlay?.openerTop
  const openerListTop = entry.listScroll?.top
  const openerWindowTop = entry.scrollY
  useEffect(() => {
    if (opener !== undefined) {
      if (opened.current === null && presentation === "panel") drawerRef.current?.focus()
      opened.current = {
        opener,
        top: openerTop,
        listTop: openerListTop,
        windowTop: openerWindowTop,
      }
      return
    }
    const last = opened.current
    opened.current = null
    if (!last?.opener) return
    // Following can scroll the list's own scrollport far enough to unmount the opener.
    const scroller = root.current?.querySelector<HTMLElement>("[data-list-scroll]")
    if (scroller && last.listTop !== undefined) scroller.scrollTop = last.listTop
    let cell = resultCell(root.current, last.opener)
    if (cell) cell.focus({ preventScroll: true })
    else if (scroller && last.windowTop !== undefined) window.scrollTo(0, last.windowTop)
    else return
    let frame: number
    let stable = 0
    const started = performance.now()
    // Rows far from the viewport are laid out from estimates (content-visibility), so one scroll
    // rarely lands exactly: scroll, let the rows near the cell render, measure again, and accept
    // the position once it has held still for a few frames.
    const restore = () => {
      if (!cell?.isConnected) {
        cell = resultCell(root.current, last.opener)
        if (!cell) {
          if (performance.now() - started <= RESTORE_LIMIT_MS)
            frame = requestAnimationFrame(restore)
          return
        }
        cell.focus({ preventScroll: true })
        stable = 0
      }
      const delta = last.top === undefined ? 0 : cell.getBoundingClientRect().top - last.top
      if (Math.abs(delta) > 1) {
        window.scrollBy({ top: delta })
        stable = 0
      } else stable += 1
      if (stable >= STABLE_FRAMES) {
        returned(last.opener)
        return
      }
      if (performance.now() - started > RESTORE_LIMIT_MS) {
        const rect = cell.getBoundingClientRect()
        if (rect.bottom < 0 || rect.top > window.innerHeight)
          cell.scrollIntoView({ block: "center" })
        return
      }
      frame = requestAnimationFrame(restore)
    }
    frame = requestAnimationFrame(restore)
    return () => {
      cancelAnimationFrame(frame)
    }
  }, [opener, openerTop, openerListTop, openerWindowTop, presentation, root])

  // Previous/next and printing links move the selection beside the drawer: keep its cell in view.
  // The modal covers the results, and closing it already returns to the opening cell.
  const followed = useRef<string | undefined>(undefined)
  const indexOf = useEffectEvent((key: string) => {
    const index = cells.findIndex((cell) => cell.key === key)
    return index < 0 ? undefined : index
  })
  useEffect(() => {
    const last = followed.current
    const byClick = clicked.current === selected
    followed.current = drawerOpen ? selected : undefined
    clicked.current = undefined
    if (!drawerOpen || selected === undefined || last === undefined || selected === last) return
    if (byClick || !root.current) return
    return followCell(root.current, selected, indexOf(selected))
  }, [drawerOpen, selected, root])

  useEffect(() => {
    if (!drawerOpen) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return
      // Dialogs (zoom, filters) and the suggestion list take Escape first.
      if (event.target instanceof Element && event.target.closest("dialog, [role=listbox]")) return
      event.preventDefault()
      close()
    }
    window.addEventListener("keydown", onKeyDown)
    return () => {
      window.removeEventListener("keydown", onKeyDown)
    }
  })

  const contentRouteKey = open ? routeKey : shown.routeKey
  const input = useMemo<CardRouteInput | null>(
    () =>
      target
        ? routeInput(
            target.namespace,
            target.key,
            contentEdition,
            (JSON.parse(contentRouteKey) as OverlayEntryState["route"] | null) ?? undefined,
          )
        : null,
    [target, contentEdition, contentRouteKey],
  )
  // Another printing of the same card keeps the card's own result cell when cells are cards;
  // otherwise the printing stands in, and previous/next find it if it is in the loaded results.
  const link = (to: OverlayLinkTarget, from?: string) => {
    const next = new URLSearchParams(location.search)
    next.set(CARD_PARAM, cardParamOf(to))
    const { overlay: previous, ...list } = entry
    const sameCard =
      unit === "card" &&
      to.route?.cardId !== undefined &&
      to.route.cardId === previous?.route?.cardId
    const kept = sameCard ? previous.resultKey : undefined
    const resultKey = to.resultKey ?? kept ?? to.route?.printingId
    const state: ListEntryState = {
      ...list,
      overlay: {
        ...(resultKey === undefined ? {} : { resultKey }),
        ...(previous?.source === undefined ? {} : { source: previous.source }),
        ...(to.route ? { route: to.route } : {}),
        ...(previous?.pushed
          ? { pushed: true, depth: (previous.depth ?? 1) + (from === undefined ? 0 : 1) }
          : {}),
        // Pushing remembers the printing it left; replacing (previous/next) keeps the old one.
        ...(from === undefined
          ? previous?.previous === undefined
            ? {}
            : { previous: previous.previous }
          : { previous: from }),
        ...(previous?.listId === undefined ? {} : { listId: previous.listId }),
        ...(previous?.opener === undefined ? {} : { opener: previous.opener }),
        ...(previous?.openerRoute === undefined ? {} : { openerRoute: previous.openerRoute }),
        ...(previous?.openerTop === undefined ? {} : { openerTop: previous.openerTop }),
      },
    }
    return {
      to: { pathname: location.pathname, search: `?${next.toString()}` },
      state,
      back: from !== undefined && previous?.previous === to.printingId,
    }
  }
  const frame: CardFrame | null = target
    ? {
        entry: {
          background,
          source: overlay?.source ?? "results",
          pages,
          ...(selected === undefined ? {} : { resultKey: selected }),
          ...(overlay?.route ? { route: overlay.route } : {}),
        },
        key: target.key,
        link,
        onPlaced: (resultKey) => {
          if (contentParam !== null) setPlaced({ param: contentParam, key: resultKey })
        },
        onClose: close,
        onReport: (draft) => {
          setReport({ draft, presentation })
        },
        ...(deckAction ? { deckAction } : {}),
      }
    : null
  const content = input && frame ? <CardOverlayContent input={input} frame={frame} /> : null

  return {
    presentation,
    open,
    selected,
    openInPlace,
    close,
    drawer: drawerShown ? (
      <aside
        ref={drawerRef}
        tabIndex={-1}
        data-card-overlay=""
        data-side={side}
        data-state={drawerOpen ? "open" : "closing"}
        aria-label={t("cardPage.panel")}
        aria-hidden={drawerOpen ? undefined : true}
        inert={!drawerOpen}
        className={cn(DRAWER_CLASS, DRAWER_SIDE_CLASS[side])}
        style={{ width: `var(${DRAWER_WIDTH_VAR}, ${String(width)}px)` }}
      >
        <DrawerHandle side={side} />
        <div data-card-scroll="" className="@container min-w-0 flex-1 overflow-y-auto">
          {content}
        </div>
      </aside>
    ) : null,
    modal: (
      <>
        <Dialog
          open={open && presentation === "modal"}
          onClose={close}
          title={t("cardPage.panel")}
          variant="card"
          bare
        >
          {open && presentation === "modal" && (
            <div data-card-overlay="" className="@container min-h-full">
              {content}
            </div>
          )}
        </Dialog>
        <CardReportDialog draft={report?.draft ?? null} onClose={closeReport} />
      </>
    ),
  }
}
