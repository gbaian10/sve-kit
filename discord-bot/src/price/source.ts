import { readFile } from "node:fs/promises"

import {
  decodeIndex,
  decodeLatest,
  decodeShops,
  type LatestPrices,
  type PriceIndex,
  shopEntry,
  type Shops,
} from "../../../web/src/prices/data"
import { INDEX_KEY, PRICE_PREFIX } from "../../../web/src/prices/paths"
import { parseEnv } from "../env-file"

// The quotes are private: they are read, with a service credential, from a site that keeps
// them behind an access check. Which site and which credential are settings; neither is
// written here, and nothing here logs what it reads.

/** Where the quotes are read from. */
export interface PriceSource {
  /** The site's origin, without a trailing slash. */
  readonly origin: string
  /** A `KEY=value` file holding the id and the secret of a Cloudflare Access service token. */
  readonly accessFile: string
}

export interface PriceBook {
  readonly index: PriceIndex
  readonly shops: Shops
  readonly printings: LatestPrices["printings"]
}

type Failure = "credentials" | "access" | "missing" | "http" | "network" | "invalid"
export type PrivatePrices =
  | {
      readonly book: PriceBook
      /** When the site last gave or confirmed the index the book was drawn from. */
      readonly checkedAt: number
    }
  | { readonly failure: Failure }

class PriceError extends Error {
  readonly reason: Failure

  constructor(reason: Failure) {
    super(reason)
    this.reason = reason
  }
}

interface AccessHeaders {
  readonly "CF-Access-Client-Id": string
  readonly "CF-Access-Client-Secret": string
}

async function accessHeaders(file: string): Promise<AccessHeaders> {
  try {
    const env = [...parseEnv(await readFile(file, "utf8"))]
    const id = env.filter(([key]) => key.toUpperCase().includes("ID"))
    const secret = env.filter(([key]) => key.toUpperCase().includes("SECRET"))
    if (id.length === 1 && secret.length === 1 && id[0]?.[1] && secret[0]?.[1])
      return { "CF-Access-Client-Id": id[0][1], "CF-Access-Client-Secret": secret[0][1] }
  } catch {
    // Filesystem errors may include private paths.
  }
  throw new PriceError("credentials")
}

/**
 * How a stage came by its file: downloaded, confirmed unchanged by the site (the index only),
 * taken from memory without asking, or waited for while another look-up downloaded it.
 */
export type PriceVia = "fetched" | "revalidated" | "cached" | "joined"

/**
 * Reports how long a stage of loading took, how many bytes it downloaded, and how it came by
 * its file (absent for reading the credential).
 */
export type PriceTiming = (
  stage: "access" | "index" | "shops" | "latest",
  ms: number,
  bytes?: number,
  via?: PriceVia,
) => void

/** Numeric fields only because the price data is private. */
export interface PriceCacheReport {
  /** Look-ups since the reader was made. */
  readonly lookups: number
  readonly files: number
  readonly bytes: number
  /** Files let go since the last report: least recently used, and no longer in the index. */
  readonly droppedLru: number
  readonly droppedUnlisted: number
  /** Files too large to hold since the last report, used once and not kept. */
  readonly tooLarge: number
}

interface PriceCachePolicy {
  /** How long a lookup may use an index without a new confirmation from the site. */
  readonly indexTtlMs: number
  /** Prime the index on startup and revalidate it ahead of expiry when the TTL is positive. */
  readonly refreshIndex: boolean
  /** The most bytes of files held, as downloaded (before decoding). */
  readonly maxBytes: number
  readonly report: (state: PriceCacheReport) => void
}

export const DEFAULT_INDEX_TTL_SECONDS = 60
export const DEFAULT_CACHE_MIB = 64
const MAX_CACHED_FILES = 256
const REPORT_EVERY = 100
const REQUEST_TIMEOUT_MS = 15_000

const DEFAULT_POLICY: PriceCachePolicy = {
  indexTtlMs: DEFAULT_INDEX_TTL_SECONDS * 1000,
  refreshIndex: false,
  maxBytes: DEFAULT_CACHE_MIB * 1024 * 1024,
  report: () => undefined,
}

/** Reads the quotes of a family of sets; `undefined` reads the index alone. */
export type PrivatePriceReader = (
  family: string | undefined,
  timing?: PriceTiming,
) => Promise<PrivatePrices>

const ignoreTiming: PriceTiming = () => undefined

interface HeldIndex {
  readonly index: PriceIndex
  readonly keys: ReadonlySet<string>
  readonly etag: string | null
  readonly checkedAt: number
}

interface BackgroundIndex {
  headers?: AccessHeaders
}

/** The content-addressed files an index names, which are the only ones worth holding. */
function listed(index: PriceIndex): Set<string> {
  const keys = new Set([index.shops])
  for (const family of Object.values(index.families))
    if (family.latest !== null) keys.add(family.latest)
  return keys
}

export function privatePriceReader(
  source: PriceSource,
  policy: Partial<PriceCachePolicy> = {},
): PrivatePriceReader {
  const { indexTtlMs, refreshIndex, maxBytes, report } = {
    ...DEFAULT_POLICY,
    ...policy,
  }
  let held: HeldIndex | undefined
  let refreshTimer: ReturnType<typeof setTimeout> | undefined
  let backgroundIndex: BackgroundIndex | undefined
  // Map order is use order: the first entry is the least recently used.
  const files = new Map<string, { readonly value: unknown; readonly bytes: number }>()
  let fileBytes = 0
  let lookups = 0
  const pending = { droppedLru: 0, droppedUnlisted: 0, tooLarge: 0 }
  const flights = new Map<string, Promise<unknown>>()

  function sendReport(): void {
    report({ lookups, files: files.size, bytes: fileBytes, ...pending })
    pending.droppedLru = pending.droppedUnlisted = pending.tooLarge = 0
  }

  function drop(key: string): void {
    const file = files.get(key)
    if (file === undefined) return
    files.delete(key)
    fileBytes -= file.bytes
  }

  function keep(key: string, value: unknown, bytes: number): void {
    // A file this large would push out most of the rest for a single family.
    if (bytes > maxBytes / 2) {
      pending.tooLarge++
      sendReport()
      return
    }
    // A download that started before the index moved on is used once and not kept.
    if (!held?.keys.has(key)) return
    drop(key)
    files.set(key, { value, bytes })
    fileBytes += bytes
    let dropped = false
    for (const [old] of files) {
      if (fileBytes <= maxBytes && files.size <= MAX_CACHED_FILES) break
      drop(old)
      pending.droppedLru++
      dropped = true
    }
    if (dropped) sendReport()
  }

  async function once<T>(key: string, onJoined: () => void, work: () => Promise<T>): Promise<T> {
    const running = flights.get(key) as Promise<T> | undefined
    if (running !== undefined) {
      try {
        return await running
      } finally {
        onJoined()
      }
    }
    // Settled before anyone awaiting it resumes: a failure is not handed to a later look-up.
    const started = work().finally(() => flights.delete(key))
    flights.set(key, started)
    return started
  }

  async function send(
    key: string,
    headers: AccessHeaders & { readonly "If-None-Match"?: string },
    signal: AbortSignal,
  ): Promise<Response> {
    try {
      return await fetch(`${source.origin}${PRICE_PREFIX}/${key}`, {
        headers: { ...headers, Accept: "application/json", "Cache-Control": "no-cache" },
        cache: "no-cache",
        redirect: "manual",
        signal,
      })
    } catch {
      throw new PriceError("network")
    }
  }

  async function read<T>(
    response: Response,
    signal: AbortSignal,
    decode: (json: unknown) => T,
    downloaded: (bytes: number) => void,
  ): Promise<{ value: T; bytes: number }> {
    if (response.status === 404) throw new PriceError("missing")
    if (
      response.status === 401 ||
      response.status === 403 ||
      (response.status >= 300 && response.status < 400)
    )
      throw new PriceError("access")
    if (!response.ok) throw new PriceError("http")
    try {
      const body = await response.arrayBuffer()
      downloaded(body.byteLength)
      return { value: decode(JSON.parse(new TextDecoder().decode(body))), bytes: body.byteLength }
    } catch {
      throw new PriceError(signal.aborted ? "network" : "invalid")
    }
  }

  function scheduleIndexRefresh(delay: number): void {
    if (!refreshIndex || indexTtlMs <= 0) return
    clearTimeout(refreshTimer)
    refreshTimer = setTimeout(() => {
      const background: BackgroundIndex = {}
      void updateIndex(undefined, ignoreTiming, background)
        .catch(() => {
          scheduleIndexRefresh(indexTtlMs)
        })
        .finally(() => {
          if (backgroundIndex === background) backgroundIndex = undefined
        })
    }, delay)
    refreshTimer.unref()
  }

  function updateIndex(
    headers: AccessHeaders | undefined,
    timing: PriceTiming,
    background?: BackgroundIndex,
  ): Promise<HeldIndex> {
    const asked = performance.now()
    const since = () => Math.round(performance.now() - asked)
    const joined = () => {
      timing("index", since(), undefined, "joined")
    }
    return once(INDEX_KEY, joined, async () => {
      backgroundIndex = background
      const previous = held
      const credentials = headers ?? (await accessHeaders(source.accessFile))
      if (background !== undefined) background.headers = credentials
      const signal = AbortSignal.timeout(REQUEST_TIMEOUT_MS)
      const conditional = previous?.etag ? { "If-None-Match": previous.etag } : {}
      const response = await send(INDEX_KEY, { ...credentials, ...conditional }, signal)
      if (previous?.etag && response.status === 304) {
        await response.body?.cancel()
        held = { ...previous, checkedAt: Date.now() }
        timing("index", since(), undefined, "revalidated")
      } else {
        const { value: index } = await read(response, signal, decodeIndex, (bytes) => {
          timing("index", since(), bytes, "fetched")
        })
        const keys = listed(index)
        held = { index, keys, etag: response.headers.get("ETag"), checkedAt: Date.now() }
        let dropped = false
        for (const key of files.keys())
          if (!keys.has(key)) {
            drop(key)
            pending.droppedUnlisted++
            dropped = true
          }
        if (dropped) sendReport()
      }
      // Allow a slow revalidation to finish before expiry, even with a short TTL.
      scheduleIndexRefresh(indexTtlMs - Math.min(REQUEST_TIMEOUT_MS, indexTtlMs / 2))
      return held
    })
  }

  async function readAccess(timing: PriceTiming): Promise<AccessHeaders> {
    const opened = performance.now()
    const headers = await accessHeaders(source.accessFile)
    timing("access", Math.round(performance.now() - opened))
    return headers
  }

  async function readFreshIndex(headers: AccessHeaders, timing: PriceTiming): Promise<HeldIndex> {
    if (held !== undefined && Date.now() - held.checkedAt < indexTtlMs) {
      timing("index", 0, undefined, "cached")
      return held
    }
    return updateIndex(headers, timing)
  }

  async function readIndex(
    headers: AccessHeaders,
    timing: PriceTiming,
  ): Promise<{ held: HeldIndex; headers: AccessHeaders }> {
    const joining = flights.has(INDEX_KEY) ? backgroundIndex : undefined
    try {
      return { held: await readFreshIndex(headers, timing), headers }
    } catch (error) {
      if (
        joining === undefined ||
        !(error instanceof PriceError) ||
        (error.reason !== "credentials" && error.reason !== "access")
      )
        throw error
      // Rotation may have happened while the lookup was waiting for the background request.
      const current = await readAccess(timing)
      const sent = joining.headers
      if (
        sent?.["CF-Access-Client-Id"] === current["CF-Access-Client-Id"] &&
        sent["CF-Access-Client-Secret"] === current["CF-Access-Client-Secret"]
      )
        throw error
      return { held: await readFreshIndex(current, timing), headers: current }
    }
  }

  async function readHashed<T>(
    stage: "shops" | "latest",
    key: string,
    headers: AccessHeaders,
    decode: (json: unknown) => T,
    timing: PriceTiming,
  ): Promise<T> {
    const asked = performance.now()
    const since = () => Math.round(performance.now() - asked)
    const kept = files.get(key)
    if (kept !== undefined) {
      files.delete(key)
      files.set(key, kept)
      timing(stage, since(), undefined, "cached")
      return kept.value as T
    }
    const joined = () => {
      timing(stage, since(), undefined, "joined")
    }
    return once(key, joined, async () => {
      const signal = AbortSignal.timeout(REQUEST_TIMEOUT_MS)
      const { value: file, bytes } = await read(
        await send(key, headers, signal),
        signal,
        decode,
        (bytes) => {
          timing(stage, since(), bytes, "fetched")
        },
      )
      keep(key, file, bytes)
      return file
    })
  }

  scheduleIndexRefresh(0)

  return async (family, timing = ignoreTiming) => {
    lookups++
    if (lookups % REPORT_EVERY === 0) sendReport()
    try {
      const {
        held: { index, checkedAt },
        headers,
      } = await readIndex(await readAccess(timing), timing)
      const latest = family === undefined ? undefined : shopEntry(index.families, family)?.latest
      if (!family || !latest) return { book: { index, shops: {}, printings: {} }, checkedAt }
      const [shops, prices] = await Promise.all([
        readHashed("shops", index.shops, headers, decodeShops, timing),
        readHashed("latest", latest, headers, (json) => decodeLatest(json, family), timing),
      ])
      return { book: { index, shops, printings: prices.printings }, checkedAt }
    } catch (error) {
      return { failure: error instanceof PriceError ? error.reason : "invalid" }
    }
  }
}
