import { prepareCatalog } from "./catalog"
import { fetchBytes, type Fetcher, NetworkError } from "./cdn"
import { SNAPSHOT_DECODER_ID } from "./decoder-id"
import { createDecoder } from "./format-v3/decoder"
import { SnapshotError } from "./format-v3/errors"
import {
  arrayValue,
  canonicalText,
  integerValue,
  type JsonObject,
  type JsonValue,
  objectValue,
  parseJson,
  stringValue,
} from "./format-v3/json"
import {
  CARD_LOCATION_PURPOSE,
  type CardLocation,
  catalogKeys,
  type Files,
  findBase,
  type Fragment,
  isCompatible,
  joinDetail,
  requireManifestShape,
} from "./format-v3/reader"
import { checkEntry, chooseIndexEntry, indexEntries, requireIndexFormat } from "./index-entry"
import { transferDigest } from "./integrity"
import { MetadataBytes } from "./metadata"
import { rawBlobDescriptor, RawBlobStore } from "./raw-blobs"
import { appRequests, requestQueue } from "./request-queue"
import { VerifiedCache } from "./verified-cache"

type LoadPhase = "index" | "manifest" | "config" | "bootstrap" | "search" | "images"
type ErrorKind = "network" | "incompatible" | "corrupt"
interface LoadFailure {
  readonly kind: ErrorKind
  readonly detail: string
}
export type SnapshotStatus =
  | { readonly state: "idle" }
  /** During the bootstrap phase of a first download, `done` of `total` startup files have arrived. */
  | {
      readonly state: "loading"
      readonly phase: LoadPhase
      readonly done?: number
      readonly total?: number
    }
  /**
   * `updating` is the phase of a reload while the previous snapshot stays active; `updateError`
   * is set when such a reload failed.
   */
  | {
      readonly state: "ready"
      readonly dataVersion: string
      /** Set by the search worker's status: the active manifest, for the about block. */
      readonly manifestHash?: string
      readonly publishedAt?: string
      readonly formatVersion?: string
      /** `previous`: the version index's current entry needs a newer reader than this site. */
      readonly entrySource?: "current" | "previous"
      readonly updating?: LoadPhase
      readonly updateError?: LoadFailure
      readonly outdated?: boolean
      /** Local verified data has not yet been confirmed by the server this session. */
      readonly unconfirmed?: boolean
    }
  | ({ readonly state: "error" } & LoadFailure)

export interface LoadedSnapshot {
  readonly dataVersion: string
  readonly region?: "jp" | "en"
  readonly printingReady?: boolean
  readonly cardOnly?: true
  readonly entrySource?: "current" | "previous"
  readonly manifestHash: string
  readonly manifest: JsonObject
  readonly files: Files
  readonly config: JsonObject
  /** Every bootstrap fragment, decoded; detail files are joined onto these on demand. */
  readonly bootstrap: readonly Fragment[]
}

export interface SnapshotClientOptions {
  readonly region?: "jp" | "en"
  /** Load just the verified manifest and config for a standalone card route. */
  readonly cardOnly?: boolean
  readonly fetch?: Fetcher
  /** `index`: the current/previous version index (format §4.1); `preview`: a preview root's pointer file. */
  readonly entry?: "index" | "preview"
  /** One immutable manifest, supplied by a trusted match build. */
  readonly pinnedManifest?: string
  readonly detailCacheSize?: number
  readonly cacheStorage?: CacheStorage
  /** Set to false for consumers that cannot load a separate decoder worker script. */
  readonly useWorker?: boolean
}

export interface SnapshotClient {
  readonly base: string
  readonly status: () => SnapshotStatus
  readonly subscribe: (listener: () => void) => () => void
  /** Resolves when ready (including local data); server confirmation may still be running. */
  readonly load: () => Promise<void>
  readonly retry: () => Promise<void>
  /** Reads the version index again even when ready; the active snapshot only changes on success. */
  readonly reload: () => Promise<void>
  readonly setRegion?: (region: "jp" | "en") => void
  readonly selectRegion?: (region: "jp" | "en") => Promise<void>
  readonly snapshot: () => LoadedSnapshot | null
  /** Loads another catalog without changing the active region or its readiness. */
  readonly catalog?: (region: "jp" | "en", signal: AbortSignal) => Promise<LoadedSnapshot>
  /** Looks up one card in the adopted manifest without starting another region's catalog. */
  readonly cardLocation?: (
    manifestHash: string,
    region: "jp" | "en",
    cardId: string,
  ) => Promise<CardLocation | undefined>
  readonly cardLocations?: (
    manifestHash: string,
    region: "jp" | "en",
  ) => Promise<ReadonlyMap<string, CardLocation>>
  /** A text, history or images file, decoded and joined onto its bootstrap base; cached LRU. */
  readonly fragments: (
    fileKey: string,
    backgroundSignal?: AbortSignal,
    manifestHash?: string,
    card?: { readonly id: string; readonly bootstrap: readonly Fragment[] },
  ) => Promise<readonly Fragment[]>
  readonly prefetchPrintings?: () => Promise<void>
}

const INDEX_PATH = "snapshots/versions/index.json"
// Preview roots have no permanent index (format §4.2); until #4 Q12 settles, dev reads this pointer.
const PREVIEW_POINTER = "snapshots/preview/current.json"
// The record format stays part of the storage namespace alongside the decoder identity.
const SNAPSHOT_RECORD_FORMAT = 2
class Superseded extends Error {}

function failureOf(error: unknown): LoadFailure {
  if (error instanceof NetworkError) return { kind: "network", detail: error.message }
  if (error instanceof SnapshotError) {
    return error.code === "unsupported-version"
      ? { kind: "incompatible", detail: error.message }
      : { kind: "corrupt", detail: error.message }
  }
  return { kind: "corrupt", detail: error instanceof Error ? error.message : String(error) }
}

export function createSnapshotClient(
  base: string,
  options: SnapshotClientOptions = {},
): SnapshotClient {
  return snapshotClient(base, options, () => undefined)
}

function snapshotClient(
  base: string,
  options: SnapshotClientOptions,
  externalCheck: () => void,
): SnapshotClient {
  const requests = options.fetch ? requestQueue(options.fetch) : appRequests
  const fetcher = requests.foreground
  const entry = options.entry ?? "index"
  const pinned = options.pinnedManifest
  const decode = createDecoder(options.useWorker)
  const raw = new RawBlobStore(
    base,
    fetcher,
    options.cacheStorage ?? globalThis.caches,
    requests.background,
  )
  const stored = new VerifiedCache(
    base,
    "snapshot",
    SNAPSHOT_RECORD_FORMAT,
    options.cacheStorage ?? globalThis.caches,
    SNAPSHOT_DECODER_ID,
  )
  const cacheSize = options.detailCacheSize ?? 64
  let metadata: MetadataBytes | undefined
  let detailBytes = 0
  const listeners = new Set<() => void>()
  let status: SnapshotStatus = { state: "idle" }
  let region = options.region ?? "jp"
  let generation = 0
  let printingAbort: AbortController | undefined
  const select = (next: "jp" | "en"): void => {
    if (next !== region) {
      printingAbort?.abort()
      region = next
      generation++
    }
  }
  const selectionCheck = (): (() => void) => {
    const started = generation
    return () => {
      externalCheck()
      if (started !== generation) throw new Superseded()
    }
  }
  let loaded: LoadedSnapshot | null = null
  let pending: Promise<void> | null = null
  let startup: Promise<void> | null = null
  let reloadRequested = false
  let lastRevision = -1
  let lastIndex = ""
  let detailAbort = new AbortController()
  // Settled detail files in LRU order; requests still in flight live apart so eviction never
  // drops a promise other callers are waiting on.
  let details = new Map<string, readonly Fragment[]>()
  let inflight = new Map<string, Promise<readonly Fragment[]>>()
  let locationReads = new Map<string, Promise<ReadonlyMap<string, CardLocation>>>()
  const catalogs = new Map<string, LoadedSnapshot>()
  // Comparison catalogs are complete startup sets that no record holds yet; the first adoption
  // stores one, so the next visit restores it instead of downloading again.
  const unsaved = new WeakSet<LoadedSnapshot>()
  const recordSlot = (edition: string) => `${options.cardOnly ? "card" : "snapshot"}-${edition}`
  const adoptedSlot = (edition: string) =>
    `adopted-${entry}-${options.cardOnly ? "card-" : ""}${edition}`

  const set = (next: SnapshotStatus) => {
    status = next
    for (const listener of listeners) listener()
  }
  const url = (path: string) => `${base}/${path}`

  /** Exact bytes or nothing: one retry covers a torn download, a second mismatch is corruption. */
  const fetchVerified = async (path: string, sha256: string): Promise<Uint8Array> => {
    for (let attempt = 0; ; attempt += 1) {
      const data = await fetchBytes(fetcher, url(path))
      if ((await transferDigest(data)) === sha256) return data
      if (attempt === 1)
        throw new SnapshotError("blob-integrity", `hash mismatch for ${path} after retry`)
    }
  }

  const requestEntry = (): Promise<Uint8Array> =>
    fetchBytes(fetcher, url(entry === "preview" ? PREVIEW_POINTER : INDEX_PATH), {
      cache: "no-cache",
    })

  const chooseEntry = async (
    prefetched?: Promise<Uint8Array>,
  ): Promise<{ chosen: JsonObject; source: "current" | "previous" }> => {
    if (pinned !== undefined) {
      return {
        chosen: {
          manifest_path: `snapshots/manifests/${pinned.slice(7)}.json`,
          manifest_sha256: pinned,
        },
        source: "current",
      }
    }
    const bytes = prefetched ?? requestEntry()
    if (entry === "preview") {
      const pointer = objectValue(parseJson(await bytes))
      return {
        chosen: {
          manifest_path: pointer["manifest_path"] ?? null,
          manifest_sha256: pointer["manifest_sha256"] ?? null,
        },
        source: "current",
      }
    }
    const index = objectValue(parseJson(await bytes))
    requireIndexFormat(index)
    // no-cache still lets a lagging CDN edge answer; within a session the index never goes back,
    // and one revision always has the same content.
    const revision = integerValue(index["revision"])
    if (revision < lastRevision)
      throw new SnapshotError("blob-integrity", "version index revision went backwards")
    const signature = canonicalText(index)
    if (revision === lastRevision && lastIndex !== signature)
      throw new SnapshotError("blob-integrity", "version index changed without a new revision")
    const entries = indexEntries(index)
    lastRevision = revision
    lastIndex = signature
    return chooseIndexEntry(entries)
  }

  const matchEntry = (chosen: JsonObject, manifest: JsonObject): void => {
    if (entry === "index" && pinned === undefined) checkEntry(chosen, manifest)
  }

  // A record holds what one full download verified, so it replaces the manifest, every startup
  // file and all of their checks; anything unreadable falls back to that download.
  const restore = async (
    manifestHash: string,
    selectedRegion: "jp" | "en",
    check: () => void,
  ): Promise<LoadedSnapshot | undefined> => {
    const bytes = await stored.read(recordSlot(selectedRegion), manifestHash)
    check()
    if (!bytes) return undefined
    try {
      const record = objectValue(JSON.parse(new TextDecoder().decode(bytes)) as JsonValue)
      const manifest = objectValue(record["manifest"])
      requireManifestShape(manifest)
      if (!isCompatible(manifest))
        throw new SnapshotError("unsupported-version", "stored snapshot needs another reader")
      return {
        dataVersion: stringValue(manifest["data_version"]),
        region: selectedRegion,
        ...(options.cardOnly ? { cardOnly: true as const } : {}),
        manifestHash,
        manifest,
        // Rebuild the manifest file lookup without downloading it again.
        files: new Map(
          arrayValue(manifest["files"]).map((item) => {
            const file = objectValue(item)
            return [stringValue(file["key"]), file] as const
          }),
        ),
        config: objectValue(record["config"]),
        // Written from decoded fragments by `persist` below and digest-checked on read.
        bootstrap: arrayValue(record["bootstrap"]) as unknown as Fragment[],
      }
    } catch {
      await stored.remove(recordSlot(selectedRegion), manifestHash)
      return undefined
    }
  }

  // Tens of megabytes of JSON would block input for a few hundred milliseconds in one task, so the
  // record is serialized in short slices once the page has rendered the new snapshot.
  const persist = async (snapshot: LoadedSnapshot): Promise<void> => {
    await new Promise((resolve) => {
      if (!snapshot.cardOnly && typeof requestIdleCallback === "function")
        requestIdleCallback(resolve, { timeout: 5000 })
      else setTimeout(resolve, 0)
    })
    const encoder = new TextEncoder()
    const { manifest, config, bootstrap } = snapshot
    const parts = [
      encoder.encode(
        `{"manifest":${JSON.stringify(manifest)},"config":${JSON.stringify(config)},"bootstrap":[`,
      ),
    ]
    let slice = performance.now()
    for (const [index, fragment] of bootstrap.entries()) {
      parts.push(encoder.encode(`${index ? "," : ""}${JSON.stringify(fragment)}`))
      if (performance.now() - slice > 8) {
        await new Promise((resolve) => setTimeout(resolve, 0))
        slice = performance.now()
      }
    }
    parts.push(encoder.encode("]}"))
    const payload = new Uint8Array(parts.reduce((size, part) => size + part.length, 0))
    let offset = 0
    for (const part of parts) {
      payload.set(part, offset)
      offset += part.length
    }
    await stored.write(recordSlot(snapshot.region ?? region), snapshot.manifestHash, payload)
  }

  const download = async (
    previous: LoadedSnapshot | null,
    check: () => void,
    entryBytes?: Promise<Uint8Array>,
  ): Promise<{
    readonly snapshot: LoadedSnapshot
    readonly downloaded: boolean
    readonly validate: boolean
  }> => {
    const selectedRegion = region
    const progress = (phase: LoadPhase, files?: { done: number; total: number }) => {
      check()
      set(
        previous
          ? {
              ...(status.state === "ready" ? status : {}),
              state: "ready",
              dataVersion: previous.dataVersion,
              updating: phase,
            }
          : { state: "loading", phase, ...files },
      )
    }
    progress("index")
    const { chosen, source } = await chooseEntry(entryBytes)
    check()
    // A check that finds the same manifest keeps the loaded snapshot and its caches as they are.
    if (
      previous &&
      previous.region === selectedRegion &&
      previous.manifestHash === stringValue(chosen["manifest_sha256"]) &&
      (previous.entrySource ?? "current") === source
    ) {
      matchEntry(chosen, previous.manifest)
      return { snapshot: previous, downloaded: false, validate: false }
    }
    const cached = catalogs.get(`${stringValue(chosen["manifest_sha256"])}/${selectedRegion}`)
    const restored =
      cached ?? (await restore(stringValue(chosen["manifest_sha256"]), selectedRegion, check))
    check()
    if (restored) {
      matchEntry(chosen, restored.manifest)
      try {
        const candidate = await prepareAdoption(
          restored.entrySource === source ? restored : { ...restored, entrySource: source },
          check,
          false,
        )
        return {
          snapshot: candidate,
          downloaded: cached !== undefined && unsaved.delete(cached),
          validate: false,
        }
      } catch (error) {
        check()
        if (!(error instanceof SnapshotError)) throw error
        await stored.remove(recordSlot(selectedRegion), restored.manifestHash)
        catalogs.delete(`${restored.manifestHash}/${selectedRegion}`)
      }
    }
    progress("manifest")
    const manifestBytes = await fetchVerified(
      stringValue(chosen["manifest_path"]),
      stringValue(chosen["manifest_sha256"]),
    )
    const decodedManifest = await decode({ kind: "manifest", bytes: manifestBytes })
    if (decodedManifest.kind !== "manifest") throw new SnapshotError("shape", "expected manifest")
    const { manifest, files } = decodedManifest
    matchEntry(chosen, manifest)
    const version = stringValue(manifest["format_version"])
    const configKey = stringValue(objectValue(manifest["config_ref"])["key"])
    const bootstrap: Fragment[] = []
    let config: JsonObject | null = null
    // Startup files are fetched together: one at a time cost a full round trip each, about a
    // minute behind a real CDN. Results are applied in manifest order.
    const startup = (options.cardOnly ? [configKey] : catalogKeys(files, selectedRegion)).map(
      (key) => {
        const file = files.get(key)
        if (!file) throw new SnapshotError("payload-set", "missing catalog file")
        return [key, file] as const
      },
    )
    // A first download shows how many files have arrived, so a slow start reads as progress
    // rather than a stuck page. A background update keeps the old data and needs no count.
    let done = 0
    const total = startup.filter(([, file]) => file["role"] === "bootstrap").length
    if (options.cardOnly) progress("config")
    else progress("bootstrap", { done, total })
    // One failed file cancels the rest of the batch, so a retry is not queued behind it.
    const batch = new AbortController()
    const results = await Promise.all(
      startup.map(async ([key, file]) => {
        const data = await raw.read(rawBlobDescriptor(file), { signal: batch.signal })
        const result = await decode({ kind: "file", file, bytes: data, version })
        if (file["role"] === "bootstrap") done += 1
        if (!previous && !batch.signal.aborted && file["role"] === "bootstrap")
          progress("bootstrap", { done, total })
        return { key, result }
      }),
    ).catch((error: unknown) => {
      batch.abort()
      throw error
    })
    for (const { key, result } of results) {
      if (key === configKey && result.kind === "config") config = result.value
      else if (result.kind === "fragments") bootstrap.push(...result.fragments)
      else throw new SnapshotError("shape", "unexpected startup payload")
    }
    if (!config) throw new SnapshotError("config-programs-count", "config file missing")
    if (previous?.manifestHash === stringValue(chosen["manifest_sha256"])) {
      const present = new Set(bootstrap.map((f) => f.identity))
      bootstrap.push(...previous.bootstrap.filter((f) => !present.has(f.identity)))
    }
    const snapshot: LoadedSnapshot = {
      region: selectedRegion,
      ...(options.cardOnly ? { cardOnly: true as const } : {}),
      entrySource: source,
      dataVersion: stringValue(manifest["data_version"]),
      manifestHash: stringValue(chosen["manifest_sha256"]),
      manifest,
      files,
      config,
      bootstrap,
    }
    check()
    return { snapshot, downloaded: true, validate: true }
  }

  const currentSnapshot = (candidate: LoadedSnapshot): LoadedSnapshot => {
    const current = loaded
    if (
      !current ||
      current === candidate ||
      current.manifestHash !== candidate.manifestHash ||
      current.region !== candidate.region ||
      (current.entrySource ?? "current") !== (candidate.entrySource ?? "current")
    )
      return candidate
    const available = new Set(current.bootstrap.map((fragment) => fragment.identity))
    return candidate.bootstrap.every((fragment) => available.has(fragment.identity))
      ? current
      : candidate
  }

  const prepareAdoption = async (
    initial: LoadedSnapshot,
    check: () => void,
    validate = true,
  ): Promise<LoadedSnapshot> => {
    if (initial.cardOnly) return initial
    let candidate = initial
    for (;;) {
      check()
      candidate = currentSnapshot(candidate)
      const previous = loaded
      if (previous && previous !== candidate && previous.manifestHash === candidate.manifestHash) {
        const present = new Set(candidate.bootstrap.map((fragment) => fragment.identity))
        const extra = previous.bootstrap.filter((fragment) => !present.has(fragment.identity))
        if (extra.length)
          candidate = { ...candidate, bootstrap: [...candidate.bootstrap, ...extra] }
      }
      await prepareCatalog(candidate, check, validate)
      check()
      // Printing preload may finish during a yield; compose again before warming the final key.
      if (loaded !== previous && loaded?.manifestHash === candidate.manifestHash) continue
      return candidate
    }
  }

  const adopt = (candidate: LoadedSnapshot): void => {
    // The manifest pins the same Files across regions; a prefetched destination can
    // already be reading those Files when its regional catalog is adopted.
    if (loaded?.manifestHash !== candidate.manifestHash) {
      const nextMetadata = new MetadataBytes(
        base,
        new Map(
          [...candidate.files].filter(
            ([, file]) =>
              file["role"] === "images" &&
              arrayValue(file["row_counts"]).some((c) => arrayValue(c)[0] === "printing_image"),
          ),
        ),
        fetcher,
        options.cacheStorage ?? globalThis.caches,
        requests.background,
      )
      for (const [key, cached] of catalogs)
        if (cached.manifestHash !== candidate.manifestHash) catalogs.delete(key)
      metadata?.dispose()
      detailAbort.abort()
      if (loaded) decode.cancel()
      detailAbort = new AbortController()
      detailBytes = 0
      metadata = nextMetadata
      details = new Map()
      inflight = new Map()
      locationReads = new Map()
    }
    loaded = candidate
    catalogs.set(`${candidate.manifestHash}/${candidate.region ?? region}`, candidate)
  }

  const remember = async (snapshot: LoadedSnapshot, writeSnapshot: boolean): Promise<void> => {
    const selection = {
      manifestHash: snapshot.manifestHash,
      source: snapshot.entrySource ?? "current",
      revision: lastRevision,
      index: lastIndex,
    }
    if (writeSnapshot) await persist(snapshot)
    if (pinned !== undefined) return
    // A slower serialization must not replace the selection of a newer adopted snapshot.
    if (
      loaded?.manifestHash !== snapshot.manifestHash ||
      loaded.region !== snapshot.region ||
      selection.revision !== lastRevision ||
      selection.index !== lastIndex
    )
      return
    if (!snapshot.cardOnly) await raw.retain(snapshot.files, snapshot.manifestHash)
    await stored.write(
      adoptedSlot(snapshot.region ?? region),
      "active",
      new TextEncoder().encode(JSON.stringify(selection)),
    )
  }

  const restoreAdopted = async (check: () => void): Promise<LoadedSnapshot | undefined> => {
    const selectedRegion = region
    const bytes = await stored.read(adoptedSlot(selectedRegion), "active")
    check()
    if (!bytes) return undefined
    let restoredHash: string | undefined
    try {
      const selection = objectValue(parseJson(bytes))
      const source = stringValue(selection["source"])
      if (source !== "current" && source !== "previous") return undefined
      const revision = integerValue(selection["revision"])
      const signature = stringValue(selection["index"])
      restoredHash = stringValue(selection["manifestHash"])
      const snapshot = await restore(restoredHash, selectedRegion, check)
      if (!snapshot) return undefined
      const restored = await prepareAdoption({ ...snapshot, entrySource: source }, check, false)
      if (revision > lastRevision) {
        lastRevision = revision
        lastIndex = signature
      }
      return restored
    } catch (error) {
      check()
      if (error instanceof Superseded) throw error
      if (restoredHash && error instanceof SnapshotError)
        await stored.remove(recordSlot(selectedRegion), restoredHash)
      await stored.remove(adoptedSlot(selectedRegion), "active")
      return undefined
    }
  }

  // A failed background check leaves the verified local snapshot usable with an explicit error.
  const run = async (entryBytes?: Promise<Uint8Array>): Promise<void> => {
    const previous = loaded
    const revision = lastRevision
    const check = selectionCheck()
    try {
      const { snapshot, downloaded, validate } = await download(previous, check, entryBytes)
      const candidate = currentSnapshot(await prepareAdoption(snapshot, check, validate))
      check()
      if (candidate !== loaded) adopt(candidate)
      set({
        state: "ready",
        dataVersion: candidate.dataVersion,
        ...(candidate.cardOnly
          ? {
              manifestHash: candidate.manifestHash,
              publishedAt: stringValue(candidate.manifest["published_at"]),
              formatVersion: stringValue(candidate.manifest["format_version"]),
            }
          : {}),
        ...(candidate.entrySource === "previous" ? { outdated: true } : {}),
      })
      // A restored record is already stored; serializing tens of megabytes again only costs time.
      if (!candidate.cardOnly) void remember(loaded ?? candidate, downloaded).catch(() => undefined)
      else if (candidate !== previous || revision !== lastRevision) {
        await remember(candidate, downloaded)
        if (candidate.manifestHash !== previous?.manifestHash)
          void raw.retain(candidate.files, candidate.manifestHash)
      }
    } catch (error) {
      let cause = error
      try {
        check()
      } catch (stale) {
        if (stale instanceof Superseded) {
          await run()
          return
        }
        cause = stale
      }
      const failure = failureOf(cause)
      if (previous)
        set({
          state: "ready",
          dataVersion: previous.dataVersion,
          ...(status.state === "ready" && status.unconfirmed ? { unconfirmed: true } : {}),
          outdated: true,
          updateError: failure,
        })
      else set({ state: "error", ...failure })
    } finally {
      pending = null
    }
  }

  const start = async (): Promise<void> => {
    // Leave an earlier error at once, as the plain download path does, so a new load never shows
    // the previous failure while the local record is still being read.
    if (status.state === "error") set({ state: "loading", phase: "index" })
    try {
      if (pinned !== undefined) {
        await run()
        return
      }
      const entryBytes = requestEntry()
      // Network can fail before local storage finishes; run still classifies the original rejection.
      void entryBytes.catch(() => undefined)
      let cached: LoadedSnapshot | undefined
      const check = selectionCheck()
      try {
        cached = await restoreAdopted(check)
        check()
      } catch (error) {
        if (!(error instanceof Superseded)) throw error
        cached = undefined
      }
      if (cached && cached.region === region) {
        adopt(cached)
        set({
          state: "ready",
          dataVersion: cached.dataVersion,
          unconfirmed: true,
          ...(cached.entrySource === "previous" ? { outdated: true } : {}),
        })
      }
      // Reconnection during restore must replace a request that may already have failed offline.
      pending = run(reloadRequested ? undefined : entryBytes)
      if (!cached) await pending
    } catch (error) {
      metadata?.dispose()
      metadata = undefined
      loaded = null
      set({ state: "error", ...failureOf(error) })
    } finally {
      startup = null
      reloadRequested = false
    }
  }

  const load = (): Promise<void> => {
    if (status.state === "ready") return Promise.resolve()
    if (startup) return startup
    if (pending) return pending
    startup = start()
    return startup
  }

  const facesOf = (snapshot: LoadedSnapshot): Map<string, JsonObject> => {
    const faces = new Map<string, JsonObject>()
    for (const fragment of snapshot.bootstrap) {
      if (fragment.table === "face")
        for (const row of fragment.rows) faces.set(stringValue(row["id"]), row)
    }
    return faces
  }

  const loadFile = async (
    snapshot: LoadedSnapshot,
    key: string,
    backgroundSignal?: AbortSignal,
    card?: { readonly id: string; readonly bootstrap: readonly Fragment[] },
  ): Promise<readonly Fragment[]> => {
    const file = snapshot.files.get(key)
    if (!file) throw new SnapshotError("payload-set", `unknown file ${key}`)
    const signal = backgroundSignal
      ? AbortSignal.any([detailAbort.signal, backgroundSignal])
      : detailAbort.signal
    const active = () => !signal.aborted && loaded?.manifestHash === snapshot.manifestHash
    const role = file["role"]
    if (role !== "text" && role !== "images" && role !== "bootstrap")
      throw new SnapshotError("payload-set", `${key} is not a detail file`)
    const data =
      role === "images" &&
      metadata &&
      arrayValue(file["row_counts"]).some((c) => arrayValue(c)[0] === "printing_image")
        ? await metadata.read(key, backgroundSignal === undefined, backgroundSignal)
        : await raw.read(rawBlobDescriptor(file), {
            signal,
            priority: backgroundSignal ? "low" : "foreground",
          })
    if (!active()) throw new Error("snapshot replaced")
    const version = stringValue(snapshot.manifest["format_version"])
    const result = await decode({ kind: "file", file, bytes: data, version })
    if (result.kind !== "fragments") throw new SnapshotError("shape", "expected fragments")
    const decoded = result.fragments
    if (!active()) throw new Error("snapshot replaced")
    const faces = decoded.some((fragment) => fragment.value["base"] !== null)
      ? facesOf(card ? { ...snapshot, bootstrap: card.bootstrap } : snapshot)
      : new Map<string, JsonObject>()
    const bases: Fragment[] = [...snapshot.bootstrap, ...decoded]
    for (const fragment of decoded) {
      if (fragment.value["base"] === null) continue
      const ref = objectValue(objectValue(fragment.value["base"])["file"])
      const baseKey = stringValue(ref["key"])
      if (snapshot.files.get(baseKey)?.["sha256"] !== ref["sha256"])
        throw new SnapshotError("base-missing", "exact base hash")
      if (!bases.some((f) => f.file === baseKey))
        bases.push(...(await fragments(baseKey, backgroundSignal, snapshot.manifestHash)))
    }
    if (!active()) throw new Error("snapshot replaced")
    for (const fragment of bases)
      if (fragment.table === "face")
        for (const row of fragment.rows) faces.set(stringValue(row["id"]), row)
    return decoded.map((fragment) => {
      if (fragment.value["base"] === null) return fragment
      const base = findBase(fragment, bases)
      return { ...fragment, rows: joinDetail(fragment, base, faces, card?.id) }
    })
  }

  const fragments: SnapshotClient["fragments"] = (
    fileKey,
    backgroundSignal,
    manifestHash,
    card,
  ) => {
    if (backgroundSignal?.aborted) return Promise.reject(new Error("background read cancelled"))
    const snapshot = loaded
    if (!snapshot) return Promise.reject(new SnapshotError("payload-set", "snapshot not loaded"))
    if (manifestHash !== undefined && snapshot.manifestHash !== manifestHash)
      return Promise.reject(new DOMException("snapshot replaced", "AbortError"))
    const file = snapshot.files.get(fileKey)
    const scope = file?.["purpose"] === "print-detail" ? card : undefined
    const cacheKey = scope ? `${fileKey}\0${scope.id}` : fileKey
    const cached = details.get(cacheKey)
    if (cached) {
      // Re-insert so the most recently used file is evicted last.
      details.delete(cacheKey)
      details.set(cacheKey, cached)
      return Promise.resolve(cached)
    }
    const running = backgroundSignal ? undefined : inflight.get(cacheKey)
    if (running) return running
    const started = inflight
    const promise = loadFile(snapshot, fileKey, backgroundSignal, scope)
      .catch(async (error: unknown) => {
        if (
          backgroundSignal === undefined &&
          loaded?.manifestHash === snapshot.manifestHash &&
          error instanceof NetworkError &&
          (error.status === 404 || error.status === 410)
        )
          await reload()
        throw error
      })
      .then((result) => {
        // Ignore a result for a snapshot that was replaced while the request ran.
        if (started === inflight && !backgroundSignal?.aborted) {
          if (file?.["role"] === "images") return result
          if (!details.has(cacheKey)) detailBytes += integerValue(file?.["bytes"])
          details.set(cacheKey, result)
          while (details.size > cacheSize || detailBytes > 12 * 1024 * 1024) {
            const oldest = details.keys().next().value
            if (oldest === undefined) break
            details.delete(oldest)
            detailBytes -= integerValue(snapshot.files.get(oldest.split("\0")[0] ?? "")?.["bytes"])
          }
        }
        return result
      })
      .finally(() => {
        if (!backgroundSignal && started === inflight) inflight.delete(cacheKey)
      })
    if (!backgroundSignal) inflight.set(cacheKey, promise)
    return promise
  }

  const cardLocations: NonNullable<SnapshotClient["cardLocations"]> = async (
    manifestHash,
    selectedRegion,
  ) => {
    const snapshot = loaded
    if (!snapshot || snapshot.manifestHash !== manifestHash)
      throw new DOMException("snapshot replaced", "AbortError")
    const reads = locationReads
    const signal = detailAbort.signal
    let pending = reads.get(selectedRegion)
    if (!pending) {
      const file = [...snapshot.files.values()].find(
        (file) => file["purpose"] === CARD_LOCATION_PURPOSE && file["region"] === selectedRegion,
      )
      if (!file) {
        if (!arrayValue(snapshot.manifest["regions"]).includes(selectedRegion)) return new Map()
        throw new SnapshotError("payload-set", "missing regional card location File")
      }
      pending = raw
        .read(rawBlobDescriptor(file), { signal, priority: "foreground" })
        .then(async (bytes) => {
          signal.throwIfAborted()
          const version = stringValue(snapshot.manifest["format_version"])
          const result = await decode({ kind: "file", file, bytes, version })
          if (result.kind !== "card-locations")
            throw new SnapshotError("shape", "expected card locations")
          return result.cards
        })
        .catch((error: unknown) => {
          reads.delete(selectedRegion)
          throw error
        })
      reads.set(selectedRegion, pending)
    }
    const cards = await pending
    signal.throwIfAborted()
    return cards
  }
  const cardLocation: NonNullable<SnapshotClient["cardLocation"]> = async (hash, edition, id) =>
    (await cardLocations(hash, edition)).get(id)

  let printingPending:
    { snapshot: LoadedSnapshot; generation: number; promise: Promise<void> } | undefined
  const prefetchPrintings = (): Promise<void> => {
    const snapshot = loaded
    if (!snapshot || snapshot.cardOnly || snapshot.printingReady) return Promise.resolve()
    const selectedRegion = snapshot.region ?? options.region ?? "jp"
    if (printingPending?.snapshot === snapshot && printingPending.generation === generation)
      return printingPending.promise
    const current = selectionCheck()
    const started = generation
    const abort = new AbortController()
    printingAbort = abort
    const check = () => {
      current()
      if (loaded !== snapshot) throw new Superseded()
    }
    const promise = Promise.all(
      [...snapshot.files]
        .filter(
          ([, file]) =>
            ["print", "product"].includes(stringValue(file["purpose"])) &&
            (file["region"] === null || file["region"] === selectedRegion),
        )
        .map(([key]) => fragments(key, abort.signal)),
    )
      .then(async (values) => {
        check()
        const present = new Set(snapshot.bootstrap.map((fragment) => fragment.identity))
        const supplemented: LoadedSnapshot = {
          ...snapshot,
          printingReady: true,
          bootstrap: [
            ...snapshot.bootstrap,
            ...values.flat().filter((fragment) => !present.has(fragment.identity)),
          ],
        }
        await prepareCatalog(supplemented, check, false)
        check()
        loaded = supplemented
        if (status.state === "ready") set({ ...status })
      })
      .catch((error: unknown) => {
        try {
          check()
        } catch (stale) {
          if (stale instanceof Superseded) return
          throw stale
        }
        throw error
      })
      .finally(() => {
        abort.abort()
        if (printingAbort === abort) printingAbort = undefined
        if (printingPending?.promise === promise) printingPending = undefined
      })
    printingPending = { snapshot, generation: started, promise }
    return promise
  }

  const reload = (): Promise<void> => {
    if (pending) return pending
    if (startup) {
      reloadRequested = true
      return startup.then(() => pending ?? Promise.resolve())
    }
    // Install the promise before progress listeners can request another selection.
    pending = Promise.resolve().then(() => run())
    return pending
  }

  const catalog = async (
    selectedRegion: "jp" | "en",
    signal: AbortSignal,
  ): Promise<LoadedSnapshot> => {
    await (startup ?? pending)
    const snapshot = loaded
    const started = generation
    const check = () => {
      signal.throwIfAborted()
      externalCheck()
      if (started !== generation || loaded?.manifestHash !== snapshot?.manifestHash)
        throw new DOMException("snapshot replaced", "AbortError")
    }
    check()
    // Lists hold a compact Worker index, so comparison must not download the selected catalog
    // again merely to obtain its manifest on the main thread.
    if (!snapshot) {
      const comparison = snapshotClient(
        base,
        {
          ...options,
          region: selectedRegion,
          fetch: (url, init) =>
            requests.background(url, {
              ...init,
              signal: init?.signal ? AbortSignal.any([signal, init.signal]) : signal,
            }),
        },
        check,
      )
      await comparison.load()
      check()
      const candidate = comparison.snapshot()
      if (!candidate) throw new SnapshotError("payload-set", "comparison catalog failed")
      catalogs.set(`${candidate.manifestHash}/${selectedRegion}`, candidate)
      return candidate
    }
    const key = `${snapshot.manifestHash}/${selectedRegion}`
    const cached = catalogs.get(key)
    if (cached) return cached
    const present = new Set(snapshot.bootstrap.map((fragment) => fragment.file))
    const version = stringValue(snapshot.manifest["format_version"])
    const parts = await Promise.all(
      catalogKeys(snapshot.files, selectedRegion)
        .filter((key) => !present.has(key) && snapshot.files.get(key)?.["purpose"] !== "config")
        .map(async (key) => {
          check()
          const file = snapshot.files.get(key)
          if (!file) throw new SnapshotError("payload-set", "missing catalog file")
          const bytes = await raw.read(rawBlobDescriptor(file), { signal, priority: "background" })
          check()
          const result = await decode({ kind: "file", file, bytes, version })
          if (result.kind !== "fragments")
            throw new SnapshotError("shape", "expected catalog fragments")
          return result.fragments
        }),
    )
    check()
    const candidate = {
      ...snapshot,
      region: selectedRegion,
      printingReady: false,
      bootstrap: [...snapshot.bootstrap, ...parts.flat()],
    }
    await prepareCatalog(candidate, check)
    check()
    unsaved.add(candidate)
    catalogs.set(key, candidate)
    return candidate
  }

  return {
    base,
    status: () => status,
    subscribe: (listener) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    load,
    retry: () => {
      if (status.state === "error") status = { state: "idle" }
      return load()
    },
    reload,
    setRegion: (next) => {
      if (next === region) return
      if (loaded)
        void (async () => {
          select(next)
          await reload()
        })()
      else select(next)
    },
    selectRegion: async (next) => {
      const changed = next !== region
      select(next)
      if (changed) await reload()
      else await (pending ?? startup ?? load())
      // An earlier download may have captured the previous region before this selection arrived.
      if (loaded && region === next && loaded.region !== next) await reload()
    },
    snapshot: () => loaded,
    catalog,
    cardLocation,
    cardLocations,
    fragments,
    prefetchPrintings,
  }
}
