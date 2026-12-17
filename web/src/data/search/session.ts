import { DEFAULT_QUERY } from "../../domain/query/model"
import type { Region } from "../../domain/search"
import type { PackCounts } from "../../domain/sets"
import type { QueryFailure, SearchPage, SearchQuery, SetRelease } from "./index"
import type { RecentSummary, SuggestedSummary } from "./index"
import type {
  AbilityPreview,
  LoadRequest,
  PurposeRequest,
  SearchEvent,
  SearchMetrics,
  SearchRequest,
  SearchStage,
  SearchViewOptions,
} from "./messages"
import { mainNetwork, type NetworkMessage } from "./network"
import type { CompleteView, ViewFace } from "./view"

type SearchResult =
  | { readonly phase: "pending" }
  | { readonly phase: "error"; readonly error: QueryFailure }
  | {
      readonly phase: "complete"
      readonly queryId: number
      readonly generation: number
      readonly root: string
      /** The data it was answered from; a generation number alone can be reused for newer data. */
      readonly manifestHash: string
      readonly page: SearchPage
      readonly preview?: AbilityPreview | null
      readonly view?: CompleteView
      readonly suggestions?: readonly SuggestedSummary[]
      readonly recent?: readonly RecentSummary[]
      readonly faces?: readonly ViewFace[]
      readonly releases?: readonly SetRelease[]
      readonly counts?: PackCounts
    }
export interface SearchChannelStatus {
  readonly lastInput: SearchQuery | null
  readonly result: SearchResult
  readonly previous?: Extract<SearchResult, { phase: "complete" }>
  readonly queryProgress?: { readonly done: number; readonly total: number }
}
interface LoadFailure {
  readonly kind: "load-failed" | "worker-failed" | "cancelled"
  readonly message: string
}
export interface SearchStatus {
  readonly phase: "downloading" | "ready" | "error"
  readonly generation: number | null
  /**
   * The active root and edition stay attached to old results during a replacement load; without a
   * generation, root names the root of the latest attempt.
   */
  readonly root?: string
  readonly edition?: Region
  readonly loading?: { readonly root: string; readonly edition: Region }
  readonly step?: SearchStage
  readonly updating: boolean
  readonly searchReady?: boolean
  readonly unconfirmed?: boolean
  readonly error?: LoadFailure
  readonly progress?: {
    readonly done: number
    readonly total: number
    readonly persistent: boolean
  }
  readonly dataVersion?: string
  readonly manifestHash?: string
  readonly manifestPath?: string
  readonly publishedAt?: string
  readonly formatVersion?: string
  readonly entrySource?: "current" | "previous"
}
export interface SearchTransport {
  readonly send: (request: SearchRequest) => void
  readonly dispose: () => void
}
export type SearchTransportFactory = (
  receive: (event: SearchEvent) => void,
  failed: () => void,
) => SearchTransport

const browserTransport: SearchTransportFactory = (receive, failed) => {
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" })
  const network = mainNetwork(worker)
  worker.onmessage = (event: MessageEvent<SearchEvent | NetworkMessage>) => {
    if (
      event.data.kind === "fetch" ||
      event.data.kind === "abort-fetch" ||
      event.data.kind === "fetch-reply"
    )
      network.receive(event.data)
    else receive(event.data)
  }
  worker.onerror = failed
  worker.onmessageerror = failed
  return {
    send: (request) => {
      worker.postMessage(request)
    },
    dispose: () => {
      network.dispose()
      worker.terminate()
    },
  }
}

/** A query store with its own last input and result; the session holds the shared generation. */
export interface SearchChannel {
  readonly id: number
  readonly getStatus: () => SearchChannelStatus
  readonly subscribe: (listener: () => void) => () => void
  images(printingIds: readonly string[], edition: Region): void
  neighbours(query: SearchQuery, target: string, maxItems?: number): void
  preview(printingId: string, faceId: string, language: string, edition: Region): void
  search(query: SearchQuery): void
  view(query: SearchQuery, options?: SearchViewOptions | boolean): void
  suggest(text: string, edition: Region, limit?: number): void
  recent(printingIds: readonly string[], edition: Region, by?: "card-no"): void
  releases(edition: Region): void
  count(query: SearchQuery): void
  dispose(): void
}
interface ChannelOwner {
  readonly status: () => SearchStatus
  readonly send: (request: SearchRequest) => void
  readonly close: (id: number) => void
}

class Channel implements SearchChannel {
  private readonly listeners = new Set<() => void>()
  private status: SearchChannelStatus = { lastInput: null, result: { phase: "pending" } }
  private queryId = 0
  private purpose: PurposeRequest | undefined
  private disposed = false

  private readonly owner: ChannelOwner
  readonly id: number

  constructor(owner: ChannelOwner, id: number) {
    this.owner = owner
    this.id = id
  }

  getStatus = (): SearchChannelStatus => this.status
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }
  private publish(status: SearchChannelStatus): void {
    if (this.disposed) return
    this.status =
      status.result.phase === "pending" && this.status.result.phase === "complete"
        ? { ...status, previous: this.status.result }
        : status
    for (const listener of this.listeners) listener()
  }
  view(query: SearchQuery, options?: SearchViewOptions | boolean): void {
    const viewOptions = typeof options === "boolean" ? { remember: options } : options
    this.submit({ kind: "view", query, ...viewOptions }, query)
  }
  suggest(text: string, edition: Region, limit = 8): void {
    this.submit({ kind: "suggest", text, limit }, { state: { ...DEFAULT_QUERY, text }, edition })
  }
  recent(printingIds: readonly string[], edition: Region, by?: "card-no"): void {
    this.submit(
      { kind: "recent", printingIds: printingIds.slice(0, 20), ...(by ? { by } : {}) },
      { state: DEFAULT_QUERY, edition },
    )
  }
  releases(edition: Region): void {
    this.submit({ kind: "releases" }, { state: DEFAULT_QUERY, edition })
  }
  count(query: SearchQuery): void {
    this.submit({ kind: "count", query }, query)
  }
  images(printingIds: readonly string[], edition: Region): void {
    this.submit({ kind: "images", printingIds }, { state: DEFAULT_QUERY, edition })
  }
  neighbours(query: SearchQuery, target: string, maxItems?: number): void {
    this.submit(
      { kind: "neighbours", query, target, ...(maxItems === undefined ? {} : { maxItems }) },
      query,
    )
  }
  preview(printingId: string, faceId: string, language: string, edition: Region): void {
    this.submit(
      { kind: "preview", printingId, faceId, language },
      { state: DEFAULT_QUERY, edition },
    )
  }
  search(query: SearchQuery): void {
    this.submit({ kind: "search", query }, query)
  }
  private submit(purpose: PurposeRequest, query: SearchQuery): void {
    if (this.disposed) return
    this.purpose = purpose
    this.queryId += 1
    this.publish({ lastInput: structuredClone(query), result: { phase: "pending" } })
    this.refresh(false)
  }
  refresh(invalidate = true): void {
    if (this.disposed) return
    const current = this.owner.status()
    const { result } = this.status
    // A completed answer stays while its data stays; a new generation of other data re-queries.
    if (
      invalidate &&
      result.phase === "complete" &&
      result.manifestHash === current.manifestHash &&
      result.root === current.root &&
      this.status.lastInput?.edition === current.edition
    )
      return
    if (invalidate) this.queryId += 1
    const status = this.owner.status()
    this.publish({
      ...this.status,
      result:
        status.phase === "error"
          ? {
              phase: "error",
              error: {
                kind: "load-unavailable",
                message: status.error?.message ?? "search unavailable",
              },
            }
          : { phase: "pending" },
    })
    const query = this.status.lastInput
    this.checkAvailability()
    if (status.generation !== null && query && query.edition === status.edition)
      this.owner.send({
        ...(this.purpose ?? { kind: "search", query }),
        generation: status.generation,
        channelId: this.id,
        queryId: this.queryId,
      })
  }
  supplemented(): void {
    if (
      this.purpose &&
      this.status.lastInput &&
      ["view", "recent", "suggest", "releases", "count", "images"].includes(this.purpose.kind)
    )
      this.submit(this.purpose, this.status.lastInput)
  }
  checkAvailability(): void {
    const status = this.owner.status()
    const query = this.status.lastInput
    if (!query || status.generation === null || query.edition === status.edition) return
    // A query may arrive before its edition's load starts, or outlive a load replaced by another.
    if (status.loading?.edition === query.edition) {
      if (this.status.result.phase === "error")
        this.publish({ ...this.status, result: { phase: "pending" } })
    } else
      this.publish({
        ...this.status,
        result: {
          phase: "error",
          error: { kind: "edition-not-ready", message: "edition is not ready" },
        },
      })
  }
  receive(
    event: Extract<
      SearchEvent,
      {
        kind:
          | "result"
          | "view-result"
          | "suggest-result"
          | "recent-result"
          | "preview-result"
          | "releases-result"
          | "count-result"
          | "query-progress"
          | "images-result"
          | "query-error"
      }
    >,
  ): void {
    const status = this.owner.status()
    if (this.disposed || event.generation !== status.generation || event.queryId !== this.queryId)
      return
    if (event.kind === "query-progress") {
      this.publish({ ...this.status, queryProgress: { done: event.done, total: event.total } })
      return
    }
    const current = this.status.result
    // Worker messages clone summaries. Keep their identity when only image metadata arrives.
    const view =
      event.kind !== "view-result"
        ? undefined
        : event.view.faces.length &&
            current.phase === "complete" &&
            current.queryId === event.queryId &&
            current.generation === event.generation &&
            current.view
          ? { ...current.view, faces: event.view.faces }
          : event.view
    this.publish({
      lastInput: this.status.lastInput,
      result:
        event.kind === "query-error"
          ? { phase: "error", error: event.error }
          : {
              phase: "complete",
              queryId: this.queryId,
              generation: event.generation,
              root: status.root ?? "",
              manifestHash: status.manifestHash ?? "",
              page:
                event.kind === "result"
                  ? event.page
                  : view
                    ? view.page
                    : {
                        total:
                          event.kind === "suggest-result"
                            ? event.total
                            : event.kind === "recent-result"
                              ? event.items.length
                              : event.kind === "count-result"
                                ? event.counts.cards
                                : 0,
                        offset: 0,
                        items: [],
                      },
              ...(event.kind === "images-result"
                ? { faces: event.faces }
                : view
                  ? { view }
                  : event.kind === "suggest-result"
                    ? { suggestions: event.items, ...(event.faces ? { faces: event.faces } : {}) }
                    : event.kind === "recent-result"
                      ? { recent: event.items, ...(event.faces ? { faces: event.faces } : {}) }
                      : event.kind === "preview-result"
                        ? { preview: event.preview }
                        : event.kind === "releases-result"
                          ? { releases: event.releases }
                          : event.kind === "count-result"
                            ? { counts: event.counts }
                            : {}),
            },
    })
  }
  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    this.listeners.clear()
    this.owner.close(this.id)
  }
}

/** One owner serves any number of independent hook-ready query stores. */
export class SearchSession {
  private readonly listeners = new Set<() => void>()
  private readonly channels = new Map<number, Channel>()
  private transport: SearchTransport | undefined
  private status: SearchStatus = { phase: "downloading", generation: null, updating: false }
  private nextGeneration = 0
  private nextChannel = 0
  private staging: number | null = null
  private loadRequest: LoadRequest | undefined
  private disposed = false

  private readonly factory: SearchTransportFactory
  private readonly onMetrics: ((metrics: SearchMetrics) => void) | undefined

  constructor(
    factory: SearchTransportFactory = browserTransport,
    onMetrics?: (metrics: SearchMetrics) => void,
    lazy = false,
  ) {
    this.factory = factory
    this.onMetrics = onMetrics
    if (!lazy) this.transport = this.connect()
  }
  private connect(): SearchTransport {
    const transport = this.factory(
      (event) => {
        if (this.transport === transport) this.receive(event)
      },
      () => {
        if (this.transport === transport) this.failed()
      },
    )
    return transport
  }
  getStatus = (): SearchStatus => this.status
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }
  createChannel(): SearchChannel {
    if (this.disposed) throw new Error("search session is disposed")
    const channel = new Channel(
      {
        status: this.getStatus,
        send: (request) => {
          this.send(request)
        },
        close: (id) => {
          this.channels.delete(id)
          this.send({ kind: "close-channel", channelId: id })
        },
      },
      ++this.nextChannel,
    )
    this.channels.set(channel.id, channel)
    return channel
  }
  private send(request: SearchRequest): void {
    if (!this.disposed) this.transport?.send(request)
  }
  private publish(status: SearchStatus): void {
    if (this.disposed) return
    this.status = status
    for (const listener of this.listeners) listener()
  }
  private refreshChannels(): void {
    for (const channel of this.channels.values()) channel.refresh()
  }
  load(base: string, edition: Region, entry: "index" | "preview" = "index"): void {
    if (this.disposed) return
    const generation = ++this.nextGeneration
    this.staging = generation
    this.loadRequest = { kind: "load", generation, base, edition, entry }
    const { error: _error, progress: _progress, step: _step, ...previous } = this.status
    const active = previous.generation !== null
    this.publish({
      ...previous,
      phase: active ? "ready" : "downloading",
      updating: active,
      step: "index",
      ...(active ? {} : { root: base }),
      loading: { root: base, edition },
    })
    if (!active) this.refreshChannels()
    else for (const channel of this.channels.values()) channel.checkAvailability()
    // Waiting for an explicit load avoids an endless respawn when a Worker fails during startup.
    this.transport ??= this.connect()
    this.transport.send(this.loadRequest)
  }
  private receive(event: SearchEvent): void {
    if (this.disposed) return
    if (
      event.kind === "result" ||
      event.kind === "query-error" ||
      event.kind === "view-result" ||
      event.kind === "suggest-result" ||
      event.kind === "recent-result" ||
      event.kind === "preview-result" ||
      event.kind === "releases-result" ||
      event.kind === "count-result" ||
      event.kind === "query-progress" ||
      event.kind === "images-result"
    ) {
      this.channels.get(event.channelId)?.receive(event)
      return
    }
    if (event.kind === "background-ready") {
      if (event.generation === this.status.generation)
        for (const channel of this.channels.values()) channel.supplemented()
      return
    }
    if (event.kind === "checking") {
      if (event.generation !== this.status.generation) return
      this.publish({
        ...this.status,
        unconfirmed: !!event.error,
        ...(event.entrySource ? { entrySource: event.entrySource } : {}),
        updating: false,
        ...(event.error ? { error: { kind: "load-failed", message: event.error } } : {}),
      })
      return
    }
    if (event.kind === "ready") {
      // A ready can cross a cancel or a newer load; follow the generation the Worker actually uses.
      if (this.status.generation !== null && event.generation < this.status.generation) return
      if (event.generation === this.staging) this.staging = null
      const { progress, loading } = this.status
      this.publish({
        phase: "ready",
        generation: event.generation,
        edition: event.edition,
        root: event.root,
        updating: this.staging !== null,
        ...(this.staging !== null ? { progress, loading } : {}),
        dataVersion: event.dataVersion,
        manifestHash: event.manifestHash,
        ...(event.manifestPath ? { manifestPath: event.manifestPath } : {}),
        ...(event.publishedAt === undefined ? {} : { publishedAt: event.publishedAt }),
        formatVersion: event.formatVersion,
        searchReady: event.searchReady ?? true,
        unconfirmed: event.unconfirmed ?? false,
        ...(event.entrySource ? { entrySource: event.entrySource } : {}),
      })
      this.refreshChannels()
      this.onMetrics?.(event.metrics)
      return
    }
    if (event.generation !== this.staging) return
    if (event.kind === "stage") {
      this.publish({ ...this.status, step: event.step })
    } else if (event.kind === "progress") {
      this.publish({
        ...this.status,
        progress: { done: event.done, total: event.total, persistent: event.persistent },
      })
    } else {
      this.staging = null
      const { loading: _loading, ...previous } = this.status
      this.publish({
        ...previous,
        phase: previous.generation === null ? "error" : "ready",
        updating: false,
        error: { kind: "load-failed", message: event.message },
      })
      if (previous.generation === null) this.refreshChannels()
      else for (const channel of this.channels.values()) channel.checkAvailability()
    }
  }
  private failed(): void {
    this.transport?.dispose()
    this.transport = undefined
    this.staging = null
    this.publish({
      phase: "error",
      generation: null,
      ...(this.status.root ? { root: this.status.root } : {}),
      updating: false,
      error: { kind: "worker-failed", message: "search worker failed" },
    })
    this.refreshChannels()
  }
  cancel(): void {
    if (this.staging === null || this.disposed) return
    this.send({ kind: "cancel", generation: this.staging })
    this.staging = null
    const { loading: _loading, ...previous } = this.status
    this.publish({
      ...previous,
      phase: previous.generation === null ? "error" : "ready",
      updating: false,
      error: { kind: "cancelled", message: "download cancelled" },
    })
    if (previous.generation === null) this.refreshChannels()
    else for (const channel of this.channels.values()) channel.checkAvailability()
  }
  retry(): void {
    if (this.loadRequest && !this.disposed)
      this.load(this.loadRequest.base, this.loadRequest.edition, this.loadRequest.entry)
  }
  dispose(): void {
    this.disposed = true
    this.transport?.dispose()
    for (const channel of this.channels.values()) channel.dispose()
    this.listeners.clear()
  }
}
