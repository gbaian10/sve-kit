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

async function accessHeaders(file: string): Promise<Record<string, string>> {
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

/** What the memory holds, in numbers only, for the line that lets its limits be tuned. */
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

export interface PriceCachePolicy {
  /** How long an index is used without asking the site again. */
  readonly indexTtlMs: number
  /** The most bytes of files held, as downloaded (before decoding). */
  readonly maxBytes: number
  /** The most files held, whatever their size. */
  readonly maxFiles: number
  /**
   * Called after files are let go, after a file too large to hold, and every `reportEvery`
   * look-ups.
   */
  readonly report: (state: PriceCacheReport) => void
  readonly reportEvery: number
  readonly now: () => number
}

export const DEFAULT_INDEX_TTL_SECONDS = 60
export const DEFAULT_CACHE_MIB = 64

const DEFAULT_POLICY: PriceCachePolicy = {
  indexTtlMs: DEFAULT_INDEX_TTL_SECONDS * 1000,
  maxBytes: DEFAULT_CACHE_MIB * 1024 * 1024,
  maxFiles: 256,
  report: () => undefined,
  reportEvery: 100,
  now: Date.now,
}

/** Reads the quotes of a family of sets; `undefined` reads the index alone. */
export type PrivatePriceReader = (
  family: string | undefined,
  timing?: PriceTiming,
) => Promise<PrivatePrices>

interface HeldIndex {
  readonly index: PriceIndex
  readonly etag: string | null
  readonly checkedAt: number
}

interface Downloaded {
  readonly json: unknown
  readonly bytes: number
  readonly etag: string | null
}

/** The content-addressed files an index names, which are the only ones worth holding. */
function listed(index: PriceIndex): Set<string> {
  const keys = new Set([index.shops])
  for (const family of Object.values(index.families))
    if (family.latest !== null) keys.add(family.latest)
  return keys
}

/**
 * A reader that keeps what it read in memory for the next look-ups.
 *
 * The index changes, so it is used for `indexTtlMs` and then asked again, with its ETag so an
 * unchanged one costs no download. The shops and the latest quotes of a family are in files
 * named by their content, which never change: they are held until the memory is full (least
 * recently used first) or the index stops naming them. A failed download is never held, and
 * look-ups that want the same file while it downloads wait for that one request.
 */
export function privatePriceReader(
  source: PriceSource,
  policy: Partial<PriceCachePolicy> = {},
): PrivatePriceReader {
  const { indexTtlMs, maxBytes, maxFiles, report, reportEvery, now } = {
    ...DEFAULT_POLICY,
    ...policy,
  }
  let held: HeldIndex | undefined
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
    if (held !== undefined && !listed(held.index).has(key)) return
    drop(key)
    files.set(key, { value, bytes })
    fileBytes += bytes
    let dropped = false
    for (const [old] of files) {
      if (fileBytes <= maxBytes && files.size <= maxFiles) break
      drop(old)
      pending.droppedLru++
      dropped = true
    }
    if (dropped) sendReport()
  }

  /** Runs `work` once for look-ups that ask for the same key while it runs. */
  async function once<T>(key: string, work: () => Promise<T>) {
    const running = flights.get(key) as Promise<T> | undefined
    if (running !== undefined) return { value: await running, joined: true }
    // Settled before anyone awaiting it resumes: a failure is not handed to a later look-up.
    const started = work().finally(() => flights.delete(key))
    flights.set(key, started)
    return { value: await started, joined: false }
  }

  async function send(
    key: string,
    headers: Record<string, string>,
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

  async function read(response: Response, signal: AbortSignal): Promise<Downloaded> {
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
      return {
        json: JSON.parse(new TextDecoder().decode(body)),
        bytes: body.byteLength,
        etag: response.headers.get("ETag"),
      }
    } catch {
      throw new PriceError(signal.aborted ? "network" : "invalid")
    }
  }

  function decoded<T>(decode: (json: unknown) => T, json: unknown): T {
    try {
      return decode(json)
    } catch {
      throw new PriceError("invalid")
    }
  }

  async function readIndex(
    headers: Record<string, string>,
    timing: PriceTiming,
  ): Promise<HeldIndex> {
    const asked = performance.now()
    const since = (from: number) => Math.round(performance.now() - from)
    if (held !== undefined && now() - held.checkedAt < indexTtlMs) {
      timing("index", since(asked), undefined, "cached")
      return held
    }
    const { value, joined } = await once(INDEX_KEY, async () => {
      const previous = held
      const signal = AbortSignal.timeout(15_000)
      const conditional = previous?.etag ? { "If-None-Match": previous.etag } : {}
      const response = await send(INDEX_KEY, { ...headers, ...conditional }, signal)
      if (previous?.etag && response.status === 304) {
        await response.body?.cancel()
        held = { ...previous, checkedAt: now() }
        return { held, bytes: undefined, via: "revalidated" as const }
      }
      const got = await read(response, signal)
      const index = decoded(decodeIndex, got.json)
      held = { index, etag: got.etag, checkedAt: now() }
      // Files of an older index are not asked for again: let them go now, not when memory fills.
      const names = listed(index)
      let dropped = false
      for (const key of [...files.keys()])
        if (!names.has(key)) {
          drop(key)
          pending.droppedUnlisted++
          dropped = true
        }
      if (dropped) sendReport()
      return { held, bytes: got.bytes, via: "fetched" as const }
    })
    timing("index", since(asked), joined ? undefined : value.bytes, joined ? "joined" : value.via)
    return value.held
  }

  async function readHashed<T>(
    stage: "shops" | "latest",
    key: string,
    headers: Record<string, string>,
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
    const { value, joined } = await once(key, async () => {
      const signal = AbortSignal.timeout(15_000)
      const got = await read(await send(key, headers, signal), signal)
      const file = decoded(decode, got.json)
      keep(key, file, got.bytes)
      return { file, bytes: got.bytes }
    })
    timing(stage, since(), joined ? undefined : value.bytes, joined ? "joined" : "fetched")
    return value.file
  }

  return async (family, timing = () => undefined) => {
    lookups++
    if (lookups % reportEvery === 0) sendReport()
    try {
      const opened = performance.now()
      const headers = await accessHeaders(source.accessFile)
      timing("access", Math.round(performance.now() - opened))
      const { index, checkedAt } = await readIndex(headers, timing)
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
