import { retainedReferences } from "./retained-manifests"

const MIB = 1024 * 1024
export const VIEW_BUDGET = 2 * MIB
const ROOT_BUDGET = 96 * MIB
const ORIGIN_BUDGET = 128 * MIB
const INVENTORY_MATCH_BATCH = 16

// The adopted-selection pointer names a retained manifest; losing it would drop the active choice.
const activeSelection = (url: string) => /\/active$/u.test(url)

// Layouts of earlier releases that nothing reads any more.
const RETIRED = /^sve-(images-|search-blobs:)/u

export function isDataCache(name: string): boolean {
  return /^sve-(search-|snapshot:|images-|raw:|retained:)/u.test(name)
}

/** Counts declared payload bytes without trimming or materializing decoded data. */
export async function dataCacheBytes(storage: CacheStorage): Promise<number> {
  let total = 0
  for (const name of (await storage.keys()).filter(isDataCache)) {
    const cache = await storage.open(name)
    for (const key of await cache.keys()) {
      const response = await cache.match(key)
      const size = response?.headers.get("x-sve-bytes")
      if (size == null || size.trim() === "" || !Number.isFinite(Number(size)) || Number(size) < 0)
        throw new Error("Data payload size unavailable")
      total += Number(size)
    }
  }
  return total
}

/** Automatic data caches share one budget; bitmap and user-managed offline stores have their own. */
export async function trimDataCaches(
  storage: CacheStorage,
  root: string,
  reserve = 0,
  quota = false,
  collect = false,
): Promise<boolean> {
  const budget = await readDataCacheBudget(storage, root)
  return budget.trim(reserve, quota, collect)
}

/** A quota retry reuses the same inventory before and after inserting its replacement. */
export async function readDataCacheBudget(storage: CacheStorage, root: string) {
  const encoded = encodeURIComponent(root)
  const names: string[] = []
  for (const name of (await storage.keys()).filter(isDataCache)) {
    // Left in place, they could refuse a download that fits; one that cannot go still counts.
    const gone =
      RETIRED.test(name) &&
      (await storage.delete(name).then(
        () => true,
        () => false,
      ))
    if (!gone) names.push(name)
  }
  const retained = await retainedReferences(storage, names)
  const describe = (name: string, url: string) => {
    const hash = url.match(/\/sha256%3A([a-f0-9]{64})$/u)?.[1]
    const rawHash = url.match(/\/__sve-raw\/(sha256%3A[a-f0-9]{64})\/bytes$/u)?.[1]
    const refs = retained.get(name.slice(name.lastIndexOf(":") + 1))
    const view = name.startsWith("sve-search-view:")
    return {
      name,
      root: name.endsWith(`:${encoded}`) || name.startsWith(`sve-images-${encoded}:-`),
      view,
      ...(hash ? { hash } : {}),
      ...(rawHash ? { rawHash: decodeURIComponent(rawHash) } : {}),
      protected:
        name.startsWith("sve-retained:") ||
        !!(
          refs &&
          (rawHash
            ? refs.raw.has(decodeURIComponent(rawHash))
            : hash
              ? !view && refs.manifests.has(`sha256:${hash}`)
              : activeSelection(url))
        ),
    }
  }
  const entries: {
    name: string
    cache: Cache
    url: string
    bytes: number
    root: boolean
    view: boolean
    touched: number
    hash?: string
    rawHash?: string
    protected: boolean
  }[] = []
  for (const name of names) {
    const cache = await storage.open(name)
    const keys = await cache.keys()
    // Overlap CacheStorage round trips without queuing a large raw cache's entire inventory.
    for (let start = 0; start < keys.length; start += INVENTORY_MATCH_BATCH) {
      const batch = keys.slice(start, start + INVENTORY_MATCH_BATCH)
      const responses = await Promise.all(batch.map((key) => cache.match(key)))
      for (const [i, key] of batch.entries()) {
        const response = responses[i]
        if (!response) continue
        const size = response.headers.get("x-sve-bytes")
        // Legacy automatic records can be rebuilt; avoid materializing their bodies to count.
        if (size === null || !Number.isFinite(Number(size)) || Number(size) < 0) {
          await cache.delete(key)
          continue
        }
        entries.push({
          ...describe(name, key.url),
          cache,
          url: key.url,
          bytes: Number(size),
          touched: Number(response.headers.get("x-sve-touched") ?? 0),
        })
      }
    }
  }
  let usage = {
    total: entries.reduce((n, e) => n + e.bytes, 0),
    own: entries.filter((e) => e.root).reduce((n, e) => n + e.bytes, 0),
    views: entries.filter((e) => e.root && e.view).reduce((n, e) => n + e.bytes, 0),
  }
  let generationsDirty = true
  const forget = (name: string, url: string) => {
    // Cache keys are absolute while a relative data root writes relative slots; resolve against a sibling key.
    const origin = entries.find((entry) => entry.name === name && URL.canParse(entry.url))?.url
    const resolve = (value: string) => (origin ? new URL(value, origin).href : value)
    const target = resolve(url)
    const index = entries.findIndex(
      (entry) => entry.name === name && (entry.url === url || resolve(entry.url) === target),
    )
    const previous = entries[index]
    if (!previous) return
    usage.total -= previous.bytes
    if (previous.root) usage.own -= previous.bytes
    if (previous.root && previous.view) usage.views -= previous.bytes
    entries.splice(index, 1)
  }
  const trim = async (reserve = 0, quota = false, collect = false) => {
    // Raw batch writes normally only update totals; sort and sweep when pressure requires it.
    if (
      !generationsDirty &&
      !quota &&
      !collect &&
      usage.total + reserve <= ORIGIN_BUDGET &&
      usage.own + reserve <= ROOT_BUDGET &&
      usage.views <= VIEW_BUDGET
    )
      return true
    let reclaimed = 0
    entries.sort((a, b) => a.touched - b.touched)
    const hashes = [
      ...new Set(
        entries
          .toReversed()
          .filter((e) => e.root && e.hash)
          .map((e) => e.hash),
      ),
    ].slice(0, 2)
    for (let i = entries.length - 1; i >= 0; i -= 1) {
      const e = entries[i]
      const refs = retained.get(encoded)
      if (
        e?.root &&
        !e.protected &&
        ((e.hash &&
          (!refs || collect) &&
          !(refs ? refs.manifests.has(`sha256:${e.hash}`) : hashes.includes(e.hash))) ||
          (collect && refs && e.rawHash && !refs.raw.has(e.rawHash)))
      ) {
        await e.cache.delete(e.url)
        reclaimed += e.bytes
        entries.splice(i, 1)
      }
    }
    const latestView = entries.findLast((e) => e.root && e.view)
    const pinned = (entry: (typeof entries)[number]) =>
      entry.protected ||
      entry === latestView ||
      (entry.root && entry.hash !== undefined && entry.hash === hashes[0] && !entry.view)
    let total = entries.reduce((n, e) => n + e.bytes, reserve)
    let own = entries.filter((e) => e.root).reduce((n, e) => n + e.bytes, reserve)
    let views = entries.filter((e) => e.root && e.view).reduce((n, e) => n + e.bytes, 0)
    const eviction = entries.toSorted(
      (a, b) => Number(pinned(a)) - Number(pinned(b)) || a.touched - b.touched,
    )
    for (const e of eviction) {
      if (e.protected) continue
      // An active generation that cannot fit must fall back to misses rather than exceed the budget.
      if (pinned(e) && total <= ORIGIN_BUDGET && own <= ROOT_BUDGET && views <= VIEW_BUDGET)
        continue
      if (
        (!quota || reclaimed >= reserve) &&
        total <= ORIGIN_BUDGET &&
        own <= ROOT_BUDGET &&
        views <= VIEW_BUDGET
      )
        break
      if (
        (!quota || reclaimed >= reserve) &&
        total <= ORIGIN_BUDGET &&
        (!e.root || (own <= ROOT_BUDGET && (!e.view || views <= VIEW_BUDGET)))
      )
        continue
      await e.cache.delete(e.url)
      entries.splice(entries.indexOf(e), 1)
      reclaimed += e.bytes
      total -= e.bytes
      if (e.root) own -= e.bytes
      if (e.root && e.view) views -= e.bytes
    }
    usage = { total: total - reserve, own: own - reserve, views }
    generationsDirty = false
    return (
      total <= ORIGIN_BUDGET &&
      own <= ROOT_BUDGET &&
      views <= VIEW_BUDGET &&
      (!quota || reclaimed >= reserve)
    )
  }
  return {
    fits: (blobs: readonly { readonly sha256: string; readonly bytes: number }[]) => {
      const raw = new Map(blobs.map((blob) => [blob.sha256, blob.bytes]))
      let own = 0
      let total = 0
      for (const entry of entries) {
        // Keep derived data and the previous active bytes; overlapping raw hashes count once.
        const hash = entry.root
          ? entry.url.match(/\/__sve-raw\/(sha256%3A[a-f0-9]{64})\/bytes$/u)?.[1]
          : undefined
        if (hash && raw.has(decodeURIComponent(hash))) continue
        total += entry.bytes
        if (entry.root) own += entry.bytes
      }
      const reserve = [...raw.values()].reduce((sum, bytes) => sum + bytes, 0)
      return own + reserve <= ROOT_BUDGET && total + reserve <= ORIGIN_BUDGET
    },
    trim,
    forget,
    record: (name: string, cache: Cache, url: string, bytes: number, touched: number) => {
      forget(name, url)
      const entry = { ...describe(name, url), cache, url, bytes, touched }
      entries.push(entry)
      usage.total += bytes
      if (entry.root) usage.own += bytes
      if (entry.root && entry.view) usage.views += bytes
      generationsDirty ||= entry.hash !== undefined
    },
  }
}
export type DataCacheBudget = Awaited<ReturnType<typeof readDataCacheBudget>>
let lastTouched = 0
export function bodyHeaders(bytes: number): Record<string, string> {
  lastTouched = Math.max(Date.now(), lastTouched + 1)
  return { "x-sve-bytes": String(bytes), "x-sve-touched": String(lastTouched) }
}
