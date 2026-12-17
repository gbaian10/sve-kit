import { type RefObject, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react"
import { useLocation } from "react-router"

import {
  activeSnapshotRoot,
  type AnnotatedTextResolver,
  appBackgroundDownloads,
  arrayValue,
  canonicalText,
  type Catalog,
  catalogOf,
  type CompleteView,
  type ImageFace,
  type ImageIndex,
  isSnapshotImageFace,
  type JsonObject,
  type LoadedSnapshot,
  loadImagePage,
  objectValue,
  parseJson,
  peekAnnotatedTextResolver,
  type QueryFailure,
  retainedImageIndex,
  type SearchChannel,
  type SearchChannelStatus,
  type SearchQuery,
  SearchSession,
  type SearchStatus,
  type SelectedText,
  sharedAnnotatedTextResolver,
  type SnapshotClient,
  snapshotClient,
  SnapshotError,
  type SnapshotRoot,
  type SnapshotStatus,
  standaloneCardClient,
  stringValue,
  useSnapshotRoot,
  useSnapshotStatus,
  type ViewFace,
  viewImages,
} from "../data"
import { perRelation } from "../domain/mechanics"
import { DEFAULT_QUERY } from "../domain/query/model"
import type { Region } from "../domain/search"
import { prefsStore, showsOtherEdition, usePrefs } from "../settings"

performance.mark("sve-app-start")

const FOCUS_CHECK_INTERVAL_MS = 60_000

interface ActiveWorker {
  readonly session: SearchSession
  readonly client: SnapshotClient
  start(edition: Region, force?: boolean): void
  allowCardBackground(allowed: boolean): void
}
const workers = new Map<SnapshotRoot, ActiveWorker>()
function workerOf(root: SnapshotRoot): ActiveWorker {
  const existing = workers.get(root)
  if (existing) return existing
  const detail = snapshotClient(root)
  const session = new SearchSession(undefined, undefined, true)
  let edition: Region | undefined
  let status: SnapshotStatus = { state: "idle" }
  const listeners = new Set<() => void>()
  const syncDownloads = () => {
    appBackgroundDownloads.setEnabled(prefsStore.get().backgroundDownloads)
    const next = session.getStatus()
    if (
      activeSnapshotRoot() === root &&
      (!isStandaloneCardPath(window.location.pathname) || cardBackground) &&
      next.edition &&
      next.edition === edition &&
      next.manifestPath &&
      next.manifestHash &&
      next.dataVersion
    ) {
      appBackgroundDownloads.adopt({
        base: detail.base,
        manifestPath: next.manifestPath,
        manifestHash: next.manifestHash,
        dataVersion: next.dataVersion,
        edition: next.edition,
      })
      appBackgroundDownloads.preferEdition(
        detail.base,
        showsOtherEdition(prefsStore.get(), next.edition)
          ? next.edition === "jp"
            ? "en"
            : "jp"
          : next.edition,
      )
    }
  }
  let cardBackground = false
  prefsStore.subscribe(syncDownloads)
  session.subscribe(() => {
    const next = session.getStatus()
    syncDownloads()
    status =
      next.phase === "ready"
        ? {
            state: "ready",
            dataVersion: next.dataVersion ?? "",
            ...(next.manifestHash ? { manifestHash: next.manifestHash } : {}),
            ...(next.publishedAt ? { publishedAt: next.publishedAt } : {}),
            ...(next.formatVersion ? { formatVersion: next.formatVersion } : {}),
            ...(next.entrySource ? { entrySource: next.entrySource } : {}),
            unconfirmed: next.unconfirmed ?? false,
            ...(next.updating ? { updating: next.step ?? ("index" as const) } : {}),
            ...(next.error
              ? {
                  updateError: { kind: "network" as const, detail: next.error.message },
                  outdated: true,
                }
              : {}),
          }
        : next.phase === "error"
          ? { state: "error", kind: "network", detail: next.error?.message ?? "search failed" }
          : {
              state: "loading",
              phase: next.step ?? "index",
              ...(next.step === "bootstrap" && next.progress
                ? { done: next.progress.done, total: next.progress.total }
                : {}),
            }
    for (const listener of listeners) listener()
  })
  const start = (next: Region, force = false) => {
    if (!force && edition === next && status.state !== "error") {
      syncDownloads()
      return
    }
    if (edition !== next || appBackgroundDownloads.getStatus().selection?.base !== detail.base)
      appBackgroundDownloads.adopt(null)
    edition = next
    detail.setRegion?.(next)
    session.load(detail.base, next, root === "preview" ? "preview" : "index")
  }
  let lastCheck = Date.now()
  const check = () => {
    if (activeSnapshotRoot() !== root || isStandaloneCardPath(window.location.pathname)) return
    lastCheck = Date.now()
    start(edition ?? "jp", true)
  }
  window.addEventListener("online", check)
  window.addEventListener("focus", () => {
    if (Date.now() - lastCheck >= FOCUS_CHECK_INTERVAL_MS) check()
  })
  const client: SnapshotClient = {
    ...detail,
    status: () => status,
    subscribe: (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    load: () => {
      start(edition ?? "jp")
      return Promise.resolve()
    },
    retry: () => {
      start(edition ?? "jp", true)
      return Promise.resolve()
    },
    reload: () => {
      start(edition ?? "jp", true)
      return Promise.resolve()
    },
  }
  const worker = {
    session,
    client,
    start,
    allowCardBackground(allowed: boolean) {
      cardBackground = allowed
      if (
        !allowed &&
        activeSnapshotRoot() === root &&
        isStandaloneCardPath(window.location.pathname)
      )
        appBackgroundDownloads.adopt(null)
    },
  }
  workers.set(root, worker)
  return worker
}

/** The card scanner lives under /cards but is not a card page: "scan" is not a card number. */
export const isScanPath = (pathname: string) =>
  pathname === "/cards/scan" || pathname.startsWith("/cards/scan/")
const isStandaloneCardPath = (pathname: string) =>
  pathname.startsWith("/cards/") && !isScanPath(pathname)

export function useRouteEdition(): Region {
  const location = useLocation()
  const { cardEdition } = usePrefs()
  const pathname = location.pathname
  const search = location.search
  if (
    pathname === "/cards" ||
    pathname === "/sets" ||
    pathname.startsWith("/sets/") ||
    pathname.startsWith("/decks/")
  )
    return new URLSearchParams(search).get("ed") === "en" ? "en" : "jp"
  // The deck list loads the edition a new deck is being made in; otherwise the preference.
  if (pathname === "/decks") {
    const ed = new URLSearchParams(search).get("ed")
    if (ed === "en" || ed === "jp") return ed
  }
  if (pathname.startsWith("/cards/") && !isScanPath(pathname)) {
    const params = new URLSearchParams(search)
    if (params.has("ed")) return params.get("ed") === "en" ? "en" : "jp"
    const state = location.state as { route?: { region?: string } } | null
    if (state?.route?.region === "jp" || state?.route?.region === "en") return state.route.region
    // This only schedules the first catalog. Route resolution still checks the exact raw key.
    return /en(?:-|$)/iu.test(pathname.split("/")[2] ?? "") ? "en" : "jp"
  }
  return cardEdition
}

export function useActiveSnapshot(): {
  readonly client: SnapshotClient
  readonly status: SnapshotStatus
  readonly root: SnapshotRoot
} {
  const root = useSnapshotRoot()
  const cardEdition = useRouteEdition()
  const standalone = isStandaloneCardPath(useLocation().pathname)
  const worker = workerOf(root)
  const client = standalone ? standaloneCardClient(root, cardEdition) : worker.client
  const status = useSnapshotStatus(client)
  useEffect(() => {
    if (!standalone) worker.start(cardEdition)
  }, [worker, cardEdition, standalone])
  return { client, status, root }
}

export function useCardBackground(edition: Region, ready: boolean) {
  const root = useSnapshotRoot()
  const worker = workerOf(root)
  useEffect(() => {
    worker.allowCardBackground(ready)
    if (ready) worker.start(edition)
    return () => {
      worker.allowCardBackground(false)
    }
  }, [edition, ready, worker])
}

function deferredDisposal(dispose: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined
  return {
    retain: () => {
      clearTimeout(timer)
    },
    release: () => {
      timer = setTimeout(dispose, 0)
    },
  }
}
function useWorkerChannel(identity = ""): { channel: SearchChannel; status: SearchStatus } {
  const { root } = useActiveSnapshot()
  const { session } = workerOf(root)
  const holder = useMemo(() => {
    const channel = session.createChannel()
    return {
      channel,
      identity,
      ...deferredDisposal(() => {
        channel.dispose()
      }),
    }
  }, [session, identity])
  const { channel } = holder
  useEffect(() => {
    holder.retain()
    return holder.release
  }, [holder])
  const status = useSyncExternalStore(session.subscribe, session.getStatus, session.getStatus)
  return { channel, status }
}
export interface SearchReadiness extends Omit<SearchStatus, "root" | "loading"> {
  readonly root: SnapshotRoot
  readonly requestedEdition: Region
  readonly loading?: {
    readonly root: SnapshotRoot
    readonly edition: Region
    readonly step: NonNullable<SearchStatus["step"]>
    readonly done?: number
    readonly total?: number
    readonly persistent?: boolean
  }
  readonly retry: () => void
}
export function useSearchReadiness(edition: Region): SearchReadiness {
  const { root, client } = useActiveSnapshot()
  const { session } = workerOf(root)
  const status = useSyncExternalStore(session.subscribe, session.getStatus, session.getStatus)
  const { loading: _loading, root: _root, ...state } = status
  return {
    ...state,
    root,
    requestedEdition: edition,
    retry: () => {
      void client.retry()
    },
    ...(status.loading
      ? {
          loading: {
            ...status.loading,
            root,
            step: status.step ?? ("index" as const),
            ...status.progress,
          },
        }
      : {}),
  }
}

export function useSearch(query: SearchQuery | null) {
  const { channel } = useWorkerChannel()
  const key = query ? JSON.stringify(query) : null
  useEffect(() => {
    if (key) channel.search(JSON.parse(key) as SearchQuery)
  }, [channel, key])
  return useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
}
function useSearchView(query: SearchQuery) {
  const { channel, status } = useWorkerChannel()
  const key = JSON.stringify(query)
  useEffect(() => {
    channel.view(JSON.parse(key) as SearchQuery)
  }, [channel, key])
  const channelState = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  const matches = JSON.stringify(channelState.lastInput) === key
  const result = !matches
    ? { phase: "pending" as const }
    : channelState.result.phase === "pending" &&
        channelState.previous?.view?.query.edition === query.edition
      ? channelState.previous
      : channelState.result
  const view = result.phase === "complete" ? result.view : undefined
  const images = useMemo(() => (view ? viewImages(view) : undefined), [view])
  return { result, view, images, status }
}
export function useListView(
  query: SearchQuery,
  pages: number,
  { viewportImages }: { readonly viewportImages?: true } = {},
) {
  const imageRoot = useRef<HTMLDivElement>(null)
  const { root } = useActiveSnapshot()
  const { session } = workerOf(root)
  const key = JSON.stringify(query)
  // One store per query: more pages only add channels, and the pages on screen stay until a
  // complete set (more pages, or a newer generation) replaces them.
  const store = useMemo(() => {
    const channels: SearchChannel[] = []
    const unsubs: (() => void)[] = []
    const state: {
      wanted: number
      displayedPages: readonly CompleteView["page"][]
      /** Root and manifest of the shown view: image metadata stays valid while they stay. */
      shownSnapshot: string
      value: {
        loading: boolean
        view?: CompleteView
        error?: QueryFailure
        progress?: { done: number; total: number }
      }
    } = {
      wanted: 0,
      displayedPages: [],
      shownSnapshot: "",
      value: { loading: true },
    }
    const listeners = new Set<() => void>()
    const update = () => {
      const { wanted, value, displayedPages } = state
      const results = channels.slice(0, wanted).map((channel) => channel.getStatus().result)
      const error = results.find((result) => result.phase === "error")
      const complete = results.flatMap((result) =>
        result.phase === "complete" && result.view ? [result.view] : [],
      )
      const first = complete[0]
      const provenance = results[0]
      const coherent = results.every(
        (result) =>
          result.phase === "complete" &&
          provenance?.phase === "complete" &&
          result.manifestHash === provenance.manifestHash &&
          result.root === provenance.root,
      )
      const progress = channels[0]?.getStatus().queryProgress
      const pages = complete.map((view) => view.page)
      const samePages =
        displayedPages.length === pages.length &&
        displayedPages.every((page, index) => page === pages[index])
      const snapshot =
        provenance?.phase === "complete" ? `${provenance.root}\u0000${provenance.manifestHash}` : ""
      const page =
        samePages && value.view
          ? value.view.page
          : first && { ...first.page, items: pages.flatMap((page) => page.items) }
      const shown = !error && complete.length === wanted && first && coherent && page
      state.value =
        error?.phase === "error"
          ? { ...value, error: error.error, loading: false }
          : shown
            ? {
                loading: false,
                view: {
                  ...first,
                  page,
                  faces: withShownFaces(
                    complete.flatMap((view) => view.faces),
                    snapshot === state.shownSnapshot ? value.view?.faces : undefined,
                    page.items,
                  ),
                },
              }
            : {
                ...(value.view ? { view: value.view } : {}),
                loading: true,
                ...(progress ? { progress } : {}),
              }
      if (coherent && pages.length === wanted) state.displayedPages = pages
      if (shown) state.shownSnapshot = snapshot
      for (const listener of listeners) listener()
    }
    const request = (channel: SearchChannel, page: number) => {
      channel.view(
        { ...(JSON.parse(key) as SearchQuery), offset: page * 60, limit: 60 },
        { remember: page === 0, ...(viewportImages && { viewportImages }) },
      )
    }
    const lifecycle = deferredDisposal(() => {
      unsubs.forEach((unsub) => {
        unsub()
      })
      channels.forEach((channel) => {
        channel.dispose()
      })
    })
    return {
      get: () => state.value,
      subscribe: (listener: () => void) => {
        listeners.add(listener)
        return () => listeners.delete(listener)
      },
      start: (count: number) => {
        lifecycle.retain()
        const changed = count !== state.wanted
        state.wanted = count
        while (channels.length < count) {
          const channel = session.createChannel()
          unsubs.push(channel.subscribe(update))
          channels.push(channel)
          request(channel, channels.length - 1)
        }
        // Reused channels already have answers, so any page-count change needs a recount.
        if (changed) update()
      },
      retry: () => {
        channels.slice(0, state.wanted).forEach((channel, page) => {
          if (channel.getStatus().result.phase === "error") request(channel, page)
        })
      },
      release: lifecycle.release,
    }
  }, [session, key, viewportImages])
  useEffect(() => {
    store.start(pages)
    return store.release
  }, [store, pages])
  const result = useSyncExternalStore(store.subscribe, store.get, store.get)
  const images = useVisibleResultImages(result.view, imageRoot, query.edition, viewportImages)
  const page = result.view?.page
  useEffect(() => {
    if (page) performance.mark("sve-view-ready")
  }, [page])
  return { ...result, images, imageRoot, retry: store.retry }
}

/**
 * A background phase re-queries a shown view, and its answer arrives before the Worker resends
 * image metadata. Faces of the same snapshot stay valid, so shown images do not drop back.
 */
function withShownFaces(
  faces: readonly ViewFace[],
  shown: readonly ViewFace[] | undefined,
  items: CompleteView["page"]["items"],
): readonly ViewFace[] {
  if (!shown?.length) return faces
  const supplied = new Set(faces.map((face) => face.printingId))
  const listed = new Set(items.map((item) => item.printingId))
  const kept = shown.filter((face) => !supplied.has(face.printingId) && listed.has(face.printingId))
  return kept.length ? [...faces, ...kept] : faces
}

function retainedFaces(
  channel: SearchChannel,
  root: string | undefined,
  manifestHash: string | undefined,
  edition: Region | undefined,
) {
  const collected = new Map<string, ViewFace>()
  let faces: readonly ViewFace[] = []
  const collect = () => {
    const next = channel.getStatus()
    const result = next.result
    if (
      result.phase !== "complete" ||
      !result.faces ||
      result.manifestHash !== manifestHash ||
      result.root !== root ||
      next.lastInput?.edition !== edition
    )
      return
    for (const face of result.faces) collected.set(faceKeyOf(face.printingId, face.faceId), face)
    faces = [...collected.values()]
  }
  collect()
  return {
    get: () => faces,
    subscribe: (listener: () => void) =>
      channel.subscribe(() => {
        collect()
        listener()
      }),
  }
}

/** The list can ask for exact viewport faces once its placeholders have a layout. */
function useVisibleResultImages(
  view: CompleteView | undefined,
  imageRoot: RefObject<HTMLDivElement | null>,
  edition: Region,
  viewportImages: true | undefined,
) {
  const { channel, status } = useWorkerChannel()
  const state = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  const [visiblePrintings, setVisiblePrintings] = useState<readonly string[]>([])
  const retained = useMemo(
    () => retainedFaces(channel, status.root, status.manifestHash, edition),
    [channel, status.root, status.manifestHash, edition],
  )
  const faces = useSyncExternalStore(retained.subscribe, retained.get, retained.get)
  const items = view?.page.items
  const supplied = view?.faces
  const missingPrintings = useMemo(() => {
    const present = new Set([...faces, ...(supplied ?? [])].map((face) => face.printingId))
    return new Set((items ?? []).map((item) => item.printingId).filter((id) => !present.has(id)))
  }, [items, faces, supplied])
  const missingOnly = viewportImages ? undefined : missingPrintings
  useEffect(() => {
    const root = imageRoot.current
    if (!root || missingOnly?.size === 0) return
    const visible = new Set<Element>()
    const scan = () => {
      const ids = [
        ...new Set(
          [...visible]
            .filter((node) => root.contains(node))
            .map((node) => node.getAttribute("data-image-printing") ?? ""),
        ),
      ].filter(Boolean)
      setVisiblePrintings((previous) =>
        previous.length === ids.length && previous.every((id, index) => id === ids[index])
          ? previous
          : ids,
      )
    }
    const observer =
      typeof IntersectionObserver === "undefined"
        ? undefined
        : new IntersectionObserver(
            (entries) => {
              for (const entry of entries) {
                if (entry.isIntersecting && (!viewportImages || entry.intersectionRatio > 0))
                  visible.add(entry.target)
                else visible.delete(entry.target)
              }
              scan()
            },
            {
              rootMargin: viewportImages ? "0px" : `${String(window.innerHeight * 1.5)}px 0px`,
              // A slot can touch the viewport at ratio zero before any pixels enter it.
              threshold: viewportImages ? 0.001 : 0,
            },
          )
    const observed = new Set<Element>()
    const scanNodes = () => {
      for (const node of root.querySelectorAll("[data-image-printing]")) {
        if (
          observed.has(node) ||
          (missingOnly && !missingOnly.has(node.getAttribute("data-image-printing") ?? ""))
        )
          continue
        observed.add(node)
        if (observer) observer.observe(node)
        else visible.add(node)
      }
      for (const node of observed) {
        if (root.contains(node)) continue
        observer?.unobserve(node)
        observed.delete(node)
        visible.delete(node)
      }
      scan()
    }
    const mutations = new MutationObserver(scanNodes)
    mutations.observe(root, {
      childList: true,
      subtree: true,
      attributeFilter: ["data-image-printing"],
    })
    scanNodes()
    return () => {
      observer?.disconnect()
      mutations.disconnect()
    }
  }, [imageRoot, missingOnly, viewportImages])
  const ids = JSON.stringify(visiblePrintings.filter((id) => missingPrintings.has(id)).sort())
  const waitForViewImages = !viewportImages && status.searchReady !== false
  useEffect(() => {
    const missing = JSON.parse(ids) as string[]
    if (!missing.length) return
    if (!waitForViewImages) {
      channel.images(missing, edition)
      return
    }
    const timeout = setTimeout(() => {
      channel.images(missing, edition)
    }, 250)
    return () => {
      clearTimeout(timeout)
    }
  }, [channel, ids, edition, status.root, status.manifestHash, waitForViewImages])
  const failed = state.result.phase === "error"
  return useMemo(() => {
    if (!view) return undefined
    const images = viewImages({ ...view, faces: [...faces, ...view.faces] })
    const visible = new Set(visiblePrintings)
    const prioritized = viewportImages
      ? view.page.items
          .filter(({ printingId }) => visible.has(printingId))
          .map(({ printingId }) => printingId)
      : view.page.items
          .slice(0, 60)
          .flatMap(({ summary }) =>
            summary ? [faceKeyOf(summary.printingId, summary.faceId)] : [],
          )
          .slice(0, 12)
    const eager = new Set(prioritized)
    const high = new Set(prioritized.slice(0, 6))
    const imageKey = (printingId: string, faceId: string) =>
      viewportImages ? printingId : faceKeyOf(printingId, faceId)
    return {
      ...images,
      ...(failed ? { failed: true, known: () => true } : {}),
      eager: (printingId: string, faceId: string) => eager.has(imageKey(printingId, faceId)),
      priority: (printingId: string, faceId: string) =>
        high.has(imageKey(printingId, faceId)) ? ("high" as const) : undefined,
    }
  }, [view, faces, failed, visiblePrintings, viewportImages])
}

function useSummaryImages(result: SearchChannelStatus["previous"], edition: Region) {
  const { channel, status } = useWorkerChannel(edition)
  const state = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  const retained = useMemo(
    () => retainedFaces(channel, status.root, status.manifestHash, edition),
    [channel, status.root, status.manifestHash, edition],
  )
  const faces = useSyncExternalStore(retained.subscribe, retained.get, retained.get)
  const matches = result?.root === status.root && result?.manifestHash === status.manifestHash
  const ids = JSON.stringify(
    matches
      ? (result?.suggestions ?? result?.recent ?? [])
          .flatMap((item) => (item.summary ? [item.summary.printingId] : []))
          .filter((id) => !faces.some((face) => face.printingId === id))
      : [],
  )
  useEffect(() => {
    const missing = JSON.parse(ids) as string[]
    if (missing.length) channel.images(missing, edition)
  }, [channel, ids, edition, status.root, status.manifestHash])
  const failed = state.result.phase === "error"
  return useMemo(() => {
    if (!result || !matches) return undefined
    const images = viewImages({
      query: { state: DEFAULT_QUERY, edition },
      page: result.page,
      options: {
        keywords: [],
        keywordCoverage: perRelation("unknown"),
        classes: [],
        sets: [],
        quickSets: {},
        rarities: [],
        prBadgeStyles: [],
        rarityCounts: {},
        types: [],
        typeCounts: {},
        locationCounts: {},
        traits: [],
        traitCounts: {},
        artists: [],
        artistCounts: {},
        setCounts: {},
      },
      faces,
    })
    return failed ? { ...images, failed: true, known: () => true } : images
  }, [result, matches, edition, faces, failed])
}

export function useWorkerSuggestions(
  text: string,
  edition: Region,
  enabled = true,
): SearchChannelStatus & { readonly images: ImageIndex | undefined } {
  const { channel } = useWorkerChannel(edition)
  useEffect(() => {
    if (enabled) channel.suggest(text, edition)
  }, [channel, text, edition, enabled])
  const state = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  const shown = state.result.phase === "complete" ? state.result : state.previous
  const images = useSummaryImages(shown, edition)
  return { ...state, images }
}
/** Summaries of printings by id, or by card number of this edition (`by: "card-no"`). */
export function useRecentSummaries(ids: readonly string[], edition: Region, by?: "card-no") {
  const { channel } = useWorkerChannel(JSON.stringify([ids, edition, by]))
  const key = JSON.stringify(ids)
  useEffect(() => {
    channel.recent(JSON.parse(key) as string[], edition, by)
  }, [channel, key, edition, by])
  const result = useSyncExternalStore(
    channel.subscribe,
    channel.getStatus,
    channel.getStatus,
  ).result
  const images = useSummaryImages(result.phase === "complete" ? result : undefined, edition)
  return { ...result, images }
}
export function useSetOptions() {
  const cardEdition = useRouteEdition()
  const { view, result, status } = useSearchView({
    state: DEFAULT_QUERY,
    edition: cardEdition,
    limit: 60,
  })
  return {
    sets: view?.options.sets,
    quickSets: view?.options.quickSets,
    setCounts: view?.options.setCounts,
    classes: view?.options.classes,
    rarities: view?.options.rarities,
    result,
    status,
  }
}
/** Both filter lists wait for the region's complete printing closure. */
export function usePrintingOptions() {
  const edition = useRouteEdition()
  const { view } = useSearchView({
    state: { ...DEFAULT_QUERY, rarities: ["pr"] },
    edition,
    limit: 1,
  })
  return view
    ? {
        restrictions: view.options.restrictions,
        rarity: { styles: view.options.prBadgeStyles, counts: view.options.rarityCounts },
        type: { types: view.options.types, typeCounts: view.options.typeCounts },
        location: { types: view.options.types, counts: view.options.locationCounts },
        trait: { traits: view.options.traits, counts: view.options.traitCounts },
        artist: { artists: view.options.artists, counts: view.options.artistCounts },
        classMechanisms: view.options.classMechanisms,
        collabMechanisms: view.options.collabMechanisms,
        abilityTypes: {
          coverage: view.options.abilityCoverage ?? "pending",
          unknownCards: view.options.abilityUnknownCards,
        },
        keyword: {
          keywords: view.options.keywords,
          coverage: view.options.keywordCoverage,
          unknownCards: view.options.keywordUnknownCards,
        },
      }
    : undefined
}
/** Sets with their first known release in the edition, without building a list view. */
export function useSetReleases(edition: Region) {
  const { channel } = useWorkerChannel(edition)
  useEffect(() => {
    channel.releases(edition)
  }, [channel, edition])
  return useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
}
/** The catalog of the loaded snapshot, or null while nothing is loaded yet. */
export function useCardSnapshot(standalone = false): {
  readonly client: SnapshotClient
  readonly status: SnapshotStatus
  readonly catalog: Catalog | null
} {
  const root = useSnapshotRoot()
  const edition = useRouteEdition()
  const client = standalone ? standaloneCardClient(root, edition) : snapshotClient(root)
  const status = useSnapshotStatus(client)
  const snapshot = client.snapshot()
  useEffect(() => {
    const load = standalone ? client.load() : (client.selectRegion?.(edition) ?? client.load())
    void load.catch(() => undefined)
    if (!standalone) return
    const reload = () => {
      void client.reload()
    }
    window.addEventListener("online", reload)
    return () => {
      window.removeEventListener("online", reload)
    }
  }, [client, edition, standalone])
  return { client, status, catalog: snapshot && !standalone ? catalogOf(snapshot) : null }
}

// Keep started image batches across navigation; only active viewers may schedule more (#511).
const FACE_CAP = 60
const BATCH_SIZE = 12
const CONCURRENCY = 2
const COLLECT_DEBOUNCE_MS = 100
const RETRY_COOLDOWN_MS = 10_000
const BATCH_TIMEOUT_MS = 30_000

interface ImageStore {
  running: number
  readonly listeners: Set<() => void>
  readonly failed: Map<string, number>
  readonly inflight: Set<string>
}
const imageStores = new WeakMap<LoadedSnapshot, ImageStore>()
function imageStore(snapshot: LoadedSnapshot): ImageStore {
  let store = imageStores.get(snapshot)
  if (!store) {
    store = {
      failed: new Map(),
      inflight: new Set(),
      running: 0,
      listeners: new Set(),
    }
    imageStores.set(snapshot, store)
  }
  return store
}
const faceKeyOf = (printingId: string, faceId: string) => `${printingId}\u0000${faceId}`
const faceOfNode = (node: Element): ImageFace => ({
  printingId: node.getAttribute("data-image-printing") ?? "",
  faceId: node.getAttribute("data-image-face") ?? "",
})

/** Distance from the viewport in px; 0 while any part of the box is on screen. */
function viewportDistance(node: Element, viewportHeight: number): number {
  const rect = node.getBoundingClientRect()
  if (rect.bottom < 0) return -rect.bottom
  if (rect.top > viewportHeight) return rect.top - viewportHeight
  return 0
}

export function useImageIndex(client: SnapshotClient, ready: boolean): ImageIndex | undefined {
  const snapshot = client.snapshot()
  const [, setVersion] = useState(0)
  const [visible, setVisible] = useState<ReadonlySet<string>>(new Set())
  const shownRef = useRef(visible)
  useEffect(() => {
    if (!ready || !snapshot) return
    const store = imageStore(snapshot)
    const retained = retainedImageIndex(snapshot)
    let active = true
    const bump = () => {
      if (active) setVersion((value) => value + 1)
    }
    const near = new Set<Element>()
    const onScreen = new Set<Element>()
    let timer: ReturnType<typeof setTimeout> | undefined
    // Recomputed from the current range at every start, so a batch never picks up faces that
    // left the range while an earlier batch was in flight.
    const wanted = (): ImageFace[] => {
      const viewportHeight = window.innerHeight
      const seen = new Set<string>()
      return [...near]
        .filter((node) => node.isConnected)
        .map((node) => ({ node, distance: viewportDistance(node, viewportHeight) }))
        .sort((a, b) => a.distance - b.distance)
        .map(({ node }) => faceOfNode(node))
        .filter((face) => {
          if (!isSnapshotImageFace(snapshot, face)) return false
          const key = faceKeyOf(face.printingId, face.faceId)
          if (seen.has(key)) return false
          seen.add(key)
          return true
        })
        .slice(0, FACE_CAP)
    }
    const settle = (batch: readonly ImageFace[], failed: boolean) => {
      for (const face of batch) {
        const key = faceKeyOf(face.printingId, face.faceId)
        store.inflight.delete(key)
        if (failed) store.failed.set(key, Date.now())
      }
      store.running -= 1
      for (const listener of store.listeners) listener()
    }
    const pump = () => {
      if (!active) return
      while (store.running < CONCURRENCY) {
        const batch = wanted()
          .filter((face) => {
            const key = faceKeyOf(face.printingId, face.faceId)
            return (
              !retained.known?.(face.printingId, face.faceId) &&
              !store.inflight.has(key) &&
              !store.failed.has(key)
            )
          })
          .slice(0, BATCH_SIZE)
        if (batch.length === 0) return
        for (const face of batch) store.inflight.add(faceKeyOf(face.printingId, face.faceId))
        store.running += 1
        const abort = new AbortController()
        let settled = false
        const finish = (failed: boolean) => {
          if (settled) return
          settled = true
          clearTimeout(deadline)
          settle(batch, failed)
        }
        const deadline = setTimeout(() => {
          // Expired batches must not cache late results or release their shared slot twice.
          abort.abort()
          finish(true)
        }, BATCH_TIMEOUT_MS)
        void loadImagePage(client, batch, abort.signal).then(
          () => {
            finish(false)
          },
          () => {
            finish(true)
          },
        )
      }
    }
    const collect = () => {
      pump()
      if (!active) return
      const next = new Set(
        [...onScreen]
          .filter((node) => node.isConnected)
          .map((node) => {
            const face = faceOfNode(node)
            return faceKeyOf(face.printingId, face.faceId)
          }),
      )
      // An unchanged on-screen set must not re-render the whole result list on every DOM mutation.
      const shown = shownRef.current
      if (next.size === shown.size && [...next].every((key) => shown.has(key))) return
      shownRef.current = next
      setVisible(next)
    }
    const schedule = () => {
      clearTimeout(timer)
      timer = setTimeout(collect, COLLECT_DEBOUNCE_MS)
    }
    const track =
      (set: Set<Element>, retry = false, initial = new Set<Element>()) =>
      (entries: IntersectionObserverEntry[]) => {
        let retried = false
        for (const entry of entries) {
          const initializing = initial.delete(entry.target)
          if (entry.isIntersecting) {
            const entered = !set.has(entry.target)
            set.add(entry.target)
            if (retry && entered && !initializing) {
              const face = faceOfNode(entry.target)
              const key = faceKeyOf(face.printingId, face.faceId)
              const failedAt = store.failed.get(key)
              if (failedAt !== undefined && Date.now() - failedAt >= RETRY_COOLDOWN_MS) {
                store.failed.delete(key)
                retried = true
              }
            }
          } else set.delete(entry.target)
        }
        if (retried) for (const listener of store.listeners) listener()
        schedule()
      }
    const supported = typeof IntersectionObserver !== "undefined"
    let nearHeight = window.innerHeight
    // IntersectionObserver percentages use root width, so screen-height margins need pixels.
    const createNearObserver = (initial?: Set<Element>) => {
      nearHeight = window.innerHeight
      return supported
        ? new IntersectionObserver(track(near, true, initial), {
            rootMargin: `${String(nearHeight * 0.5)}px 0px ${String(nearHeight * 1.5)}px 0px`,
          })
        : undefined
    }
    let nearObserver = createNearObserver()
    const screenObserver = supported ? new IntersectionObserver(track(onScreen)) : undefined
    const observed = new Set<Element>()
    const scan = () => {
      for (const node of document.querySelectorAll("[data-image-face]")) {
        if (observed.has(node)) continue
        observed.add(node)
        if (nearObserver && screenObserver) {
          nearObserver.observe(node)
          screenObserver.observe(node)
        } else {
          near.add(node)
          onScreen.add(node)
        }
      }
      for (const node of observed)
        if (!node.isConnected) {
          nearObserver?.unobserve(node)
          screenObserver?.unobserve(node)
          observed.delete(node)
          near.delete(node)
          onScreen.delete(node)
        }
      schedule()
    }
    const resize = () => {
      // The margins depend on the height only; width-only resizes must not rebuild every target.
      if (window.innerHeight === nearHeight) return
      nearObserver?.disconnect()
      // Resize initialization is geometry reconciliation, not a scroll-triggered retry.
      nearObserver = createNearObserver(new Set(observed))
      for (const node of observed) nearObserver?.observe(node)
      if (!supported) for (const node of observed) near.add(node)
      schedule()
    }
    const updated = () => {
      bump()
      pump()
    }
    store.listeners.add(updated)
    window.addEventListener("resize", resize)
    const mutations = new MutationObserver(scan)
    mutations.observe(document.body, { childList: true, subtree: true })
    scan()
    return () => {
      active = false
      store.listeners.delete(updated)
      window.removeEventListener("resize", resize)
      clearTimeout(timer)
      nearObserver?.disconnect()
      screenObserver?.disconnect()
      mutations.disconnect()
    }
  }, [client, ready, snapshot])
  if (!ready || !snapshot) return undefined
  const store = imageStore(snapshot)
  const retained = retainedImageIndex(snapshot)
  return {
    ...retained,
    known: (printingId, faceId) =>
      retained.known?.(printingId, faceId) === true ||
      store.failed.has(faceKeyOf(printingId, faceId)),
    failedFace: (printingId, faceId) => store.failed.has(faceKeyOf(printingId, faceId)),
    eager: (printingId, faceId) => visible.has(faceKeyOf(printingId, faceId)),
    ...(store.failed.size > 0 ? { failed: true } : {}),
  }
}

const generations = new WeakMap<LoadedSnapshot, number>()
let nextGeneration = 0

function generationOf(snapshot: LoadedSnapshot | null): number | null {
  if (!snapshot) return null
  let generation = generations.get(snapshot)
  if (generation === undefined) {
    nextGeneration += 1
    generation = nextGeneration
    generations.set(snapshot, generation)
  }
  return generation
}

// Keep all purposes pending until the full V1 resolver settles (public-annotation §4.1).

export type TextField = "name" | "effect" | "flavor" | "section"

/** `none` = this purpose does not apply to the text (no JP source, no annotation set). */
type TextPurposePhase = "pending" | "ready" | "none" | "error"

interface TextFailure {
  /** `validation`: the snapshot rejected the closure (a `public-annotation/*` code); `load`: transport. */
  readonly kind: "validation" | "load"
  readonly code?: string
  readonly message: string
}

interface TextReadiness {
  readonly root: SnapshotRoot
  readonly generation: number | null
  readonly dataVersion?: string
  readonly manifestHash?: string
  readonly edition: Region
  readonly owner: JsonObject
  /** Section ordinals retain the printing's exact source paragraph identity. */
  readonly ordinal: number | null
  readonly field: TextField
  /** Target text language of the translation row (`zh-Hant`, `ja`, `en`). */
  readonly language: string
  /** Original and translated strings with origin/authority/low_confidence. */
  readonly basic: TextPurposePhase
  /** The JP owner a `jp_source` translation was made from. */
  readonly source: TextPurposePhase
  /** Ranges, concepts, vocabulary and explanations. */
  readonly annotations: TextPurposePhase
  readonly error?: TextFailure
}

export interface AnnotatedTextState {
  readonly readiness: TextReadiness
  /** Only set once `basic` is ready; null means the owner has no such field. */
  readonly value: SelectedText | null
}

function purposesOf(
  value: SelectedText | null,
): Pick<TextReadiness, "basic" | "source" | "annotations"> {
  if (value === null) return { basic: "none", source: "none", annotations: "none" }
  const annotated = [value.original, value.translated, value.source].some(
    (text) => text !== undefined && text.annotation !== null,
  )
  return {
    basic: "ready",
    source:
      value.selection?.["basis"] === "jp_source" ? (value.source ? "ready" : "error") : "none",
    annotations: annotated || value.concepts.length > 0 ? "ready" : "none",
  }
}

/** Runs `task` after the next frame has painted; the returned function cancels it. */
export function afterPaint(task: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined
  const frame = requestAnimationFrame(() => {
    timer = setTimeout(task, 0)
  })
  return () => {
    cancelAnimationFrame(frame)
    if (timer !== undefined) clearTimeout(timer)
  }
}

export type TextPointer = {
  readonly owner: JsonObject
  readonly field: TextField
  readonly ordinal: number | null
}

function failureOf(error: unknown): TextFailure {
  return error instanceof SnapshotError
    ? { kind: "validation", code: error.code, message: error.message }
    : { kind: "load", message: error instanceof Error ? error.message : String(error) }
}

// A changed exact owner or edition must never display the previous identity's text.
export function useAnnotatedTexts(
  client: SnapshotClient,
  pointers: readonly TextPointer[],
  language: string,
  edition: Region,
  sharedResolver?: AnnotatedTextResolver | null,
): AnnotatedTextState[] {
  const root = useSnapshotRoot()
  const snapshot = client.snapshot()
  const identity = canonicalText([[...pointers], language, edition])
  const [loaded, setLoaded] = useState<{
    readonly snapshot: typeof snapshot
    readonly identity: string
    readonly results: ReadonlyMap<number, { value?: SelectedText | null; error?: TextFailure }>
  }>()
  // A text resolved earlier for this snapshot renders final on the first pass.
  const existing = sharedResolver ?? peekAnnotatedTextResolver(client)
  useEffect(() => {
    if (!snapshot) return
    let active = true
    const [currentPointers, currentLanguage] = arrayValue(parseJson(identity))
    const targetLang = stringValue(currentLanguage)
    const pending = arrayValue(currentPointers).flatMap((raw, index) => {
      const value = objectValue(raw)
      const pointer = {
        owner: objectValue(value["owner"]),
        field: stringValue(value["field"]),
        ordinal: value["ordinal"] ?? null,
      }
      const resolved = (sharedResolver ?? peekAnnotatedTextResolver(client))?.peek(
        pointer,
        targetLang,
      )
      return resolved === undefined ? [{ index, pointer }] : []
    })
    if (pending.length === 0) return
    const cancel = afterPaint(() => {
      const resolver = sharedResolver ?? sharedAnnotatedTextResolver(client)
      const settle = (
        index: number,
        result: { value?: SelectedText | null; error?: TextFailure },
      ) => {
        if (!active) return
        setLoaded((previous) => {
          const results = new Map(
            previous?.snapshot === snapshot && previous.identity === identity
              ? previous.results
              : [],
          )
          results.set(index, result)
          return { snapshot, identity, results }
        })
      }
      for (const { index, pointer } of pending)
        void resolver.resolve(pointer, targetLang).then(
          (value) => {
            settle(index, { value })
          },
          (error: unknown) => {
            settle(index, { error: failureOf(error) })
          },
        )
    })
    return () => {
      active = false
      cancel()
    }
  }, [client, sharedResolver, snapshot, identity])
  const base = {
    root,
    generation: generationOf(snapshot),
    ...(snapshot ? { dataVersion: snapshot.dataVersion, manifestHash: snapshot.manifestHash } : {}),
    language,
    edition,
  }
  return pointers.map((pointer, index) => {
    const fields = { ...base, owner: pointer.owner, ordinal: pointer.ordinal, field: pointer.field }
    const entry =
      loaded?.snapshot === snapshot && loaded.identity === identity
        ? loaded.results.get(index)
        : undefined
    const peeked = existing?.peek(pointer, language)
    const settled = entry ?? (peeked === undefined ? undefined : { value: peeked })
    if (settled === undefined)
      return {
        readiness: { ...fields, basic: "pending", source: "pending", annotations: "pending" },
        value: null,
      }
    if (settled.error)
      return {
        readiness: {
          ...fields,
          basic: "error",
          source: "error",
          annotations: "error",
          error: settled.error,
        },
        value: null,
      }
    const value = settled.value ?? null
    return { readiness: { ...fields, ...purposesOf(value) }, value }
  })
}

export function useAnnotatedText(
  client: SnapshotClient,
  owner: JsonObject,
  field: TextField,
  language: string,
  edition: Region,
  sharedResolver?: AnnotatedTextResolver | null,
  ordinal: number | null = null,
): AnnotatedTextState {
  const [state] = useAnnotatedTexts(
    client,
    [{ owner, field, ordinal }],
    language,
    edition,
    sharedResolver,
  )
  if (state === undefined) throw new Error("one pointer resolves to one state")
  return state
}

export function useNeighbours(query: SearchQuery | null, target: string | null, maxItems?: number) {
  const identity = JSON.stringify([query, maxItems])
  const { channel } = useWorkerChannel(identity)
  useEffect(() => {
    if (!query || !target) return
    const current = channel.getStatus().result
    if (
      current.phase === "complete" &&
      current.page.items.some((item) => item.key === target || item.printingId === target)
    )
      return
    channel.neighbours(query, target, maxItems)
  }, [channel, query, target, maxItems])
  const state = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  return state.result.phase === "pending" && state.previous
    ? { ...state, result: state.previous }
    : state
}

export function useAbilityPreview(
  printingId: string,
  faceId: string,
  language: string,
  edition: Region,
) {
  const identity = JSON.stringify([printingId, faceId, language, edition])
  const { channel } = useWorkerChannel(identity)
  useEffect(() => {
    channel.preview(printingId, faceId, language, edition)
  }, [channel, printingId, faceId, language, edition])
  const state = useSyncExternalStore(channel.subscribe, channel.getStatus, channel.getStatus)
  // The channel identity includes the card, face, language and edition; only its data can change.
  return state.result.phase === "pending" && state.previous && state.lastInput?.edition === edition
    ? state.previous
    : state.result
}
