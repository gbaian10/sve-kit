import { createHash } from "node:crypto"

import { afterEach, describe, expect, it, vi } from "vitest"

import { memoryCache } from "../test-utils/cache"
import {
  DEFAULT_CARDS,
  fakeScanCdn,
  fullCache,
  RUNTIME,
  SCAN_BASE,
  scanPublication,
} from "../test-utils/scan-publication"
import { createScanModelStore, ScanModelError, type ScanPart } from "./scan-models"

const WEBGPU: ScanPart = "runtime-webgpu"
const PARTS: readonly ScanPart[] = [WEBGPU, "det", "rec"]

afterEach(() => vi.restoreAllMocks())

function setup(options: { cdn?: ReturnType<typeof fakeScanCdn>; storage?: CacheStorage } = {}) {
  const cdn = options.cdn ?? fakeScanCdn()
  const storage = options.storage ?? memoryCache()
  const store = createScanModelStore({
    caches: () => storage,
    fetcher: cdn.fetcher,
    scanBase: () => SCAN_BASE,
    runtime: RUNTIME,
  })
  return { cdn, store }
}

async function downloadAll(store: ReturnType<typeof setup>["store"], edition: "jp" | "en" = "jp") {
  for (const part of PARTS) await store.download(part, edition, () => undefined)
}

async function failure(promise: Promise<unknown>): Promise<string> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ScanModelError) return error.kind
    throw error
  }
  throw new Error("expected a failure")
}

describe("scan model store", () => {
  it("lists every part as missing with its published size before anything downloads", async () => {
    const { store } = setup()
    const status = await store.status("jp")
    expect(status.manifest).toBe("ok")
    expect(status.storedBytes).toBe(0)
    expect(status.parts[WEBGPU]).toEqual({
      state: "missing",
      bytes: RUNTIME.bytes,
      missingBytes: RUNTIME.bytes,
      installed: false,
      downloadable: true,
    })
    expect(status.parts.det).toMatchObject({ state: "missing", version: 1 })
    expect(status.parts.rec).toMatchObject({
      state: "missing",
      version: 1,
      cards: 5,
      dataVersion: "2026-09-29",
    })
    expect(status.parts.rec.missingBytes).toBe(status.parts.rec.bytes)
    // The index is part of the recogniser's size; the model takes the rest.
    expect(status.parts.rec.indexBytes).toBeGreaterThan(0)
    expect(status.parts.rec.indexBytes).toBeLessThan(status.parts.rec.bytes)
  })

  it("displays the stored card-list size and downloads with decoded bytes", async () => {
    const { store: uncompressed } = setup()
    const raw = (await uncompressed.status("jp")).parts.rec
    const storedBytes = 24
    const publication = scanPublication({ cardsStoredBytes: storedBytes })
    const { store } = setup({ cdn: fakeScanCdn(publication) })
    const saving = publication.manifest.index.jp.cards.bytes - storedBytes
    const indexBytes = raw.indexBytes
    if (indexBytes === undefined) throw new Error("the fixture must include an index")
    expect((await store.status("jp")).parts.rec).toMatchObject({
      bytes: raw.bytes - saving,
      indexBytes: indexBytes - saving,
      missingBytes: raw.bytes - saving,
    })

    const progress: [number, number][] = []
    await store.download("rec", "jp", (got, total) => progress.push([got, total]))
    expect(progress.at(-1)).toEqual([raw.bytes, raw.bytes])
    const installed = await store.status("jp")
    expect(installed.parts.rec.state).toBe("ready")
    expect(installed.storedBytes).toBe(raw.bytes)
  })

  it("downloads each part with progress up to its fixed total, then reads it back from the device", async () => {
    const { cdn, store } = setup()
    const progress: [number, number][] = []
    await store.download("rec", "jp", (got, total) => progress.push([got, total]))
    const totals = new Set(progress.map(([, total]) => total))
    expect(totals.size).toBe(1)
    expect(progress.at(-1)?.[0]).toBe(progress.at(-1)?.[1])
    expect(progress.map(([got]) => got)).toEqual(
      [...progress.map(([got]) => got)].sort((a, b) => a - b),
    )
    await store.download("det", "jp", () => undefined)
    await store.download(WEBGPU, "jp", () => undefined)

    const status = await store.status("jp")
    expect(PARTS.map((part) => status.parts[part].state)).toEqual(["ready", "ready", "ready"])
    expect(status.storedBytes).toBeGreaterThan(status.parts.rec.bytes)

    cdn.setOffline(true)
    const models = await store.load("jp", "rec")
    expect(models.runtime).toHaveLength(RUNTIME.bytes)
    expect(new TextDecoder().decode(models.rec.bytes)).toBe("rec model 1")
    expect(Array.from(models.index.vectors.subarray(8, 12))).toEqual([0, 127, 0, 0])
    expect(models.index.scale[0]).toBeCloseTo(1 / 127)
    expect(models.index.hub[4]).toBeCloseTo(0.5)
    expect(models.index.cards.map((card) => card.no)).toContain("BP01-T01")
  })

  it("rejects a file whose SHA-256 does not match and keeps nothing of it", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    const recFile = scanPublication().manifest.rec.file
    cdn.corrupt(recFile)
    expect(await failure(store.download("rec", "jp", () => undefined))).toBe("integrity")
    const status = await store.status("jp")
    expect(status.parts.rec.state).toBe("missing")
    expect(status.storedBytes).toBe(0)
  })

  it("cleans up a recogniser download that fails part way, so nothing is stranded", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    await store.download("det", "jp", () => undefined)
    const before = (await store.status("jp")).storedBytes
    cdn.corrupt(scanPublication().manifest.index.jp.vectors.file)
    expect(await failure(store.download("rec", "jp", () => undefined))).toBe("integrity")
    const status = await store.status("jp")
    expect(status.storedBytes).toBe(before)
    expect(status.parts.det.state).toBe("ready")
  })

  it("does not hand the runtime to this build unless its hash is the pinned one", async () => {
    const cdn = fakeScanCdn()
    const storage = memoryCache()
    const { store: older } = setup({ cdn, storage })
    await downloadAll(older)
    const newer = createScanModelStore({
      caches: () => storage,
      fetcher: cdn.fetcher,
      scanBase: () => SCAN_BASE,
      runtime: { ...RUNTIME, sha256: "0".repeat(64) },
    })
    expect((await newer.status("jp")).parts[WEBGPU].state).toBe("update")
    await expect(newer.load("jp", "rec")).rejects.toThrow(ScanModelError)
  })

  it("downloads from the second CDN when the first cannot be reached", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    cdn.unreachable(RUNTIME.urls[0] ?? "")
    await store.download(WEBGPU, "jp", () => undefined)
    expect(cdn.requests.filter((url) => RUNTIME.urls.includes(url))).toEqual(RUNTIME.urls)
    expect((await store.status("jp")).parts[WEBGPU].state).toBe("ready")
  })

  it("preserves the installed runtime if saving an update's install record fails", async () => {
    const storage = memoryCache()
    let failRecord = false
    const open = storage.open.bind(storage)
    vi.spyOn(storage, "open").mockImplementation(async (name) => {
      const cache = await open(name)
      const put = cache.put.bind(cache)
      vi.spyOn(cache, "put").mockImplementation(async (...args) => {
        const [key] = args
        if (failRecord && typeof key === "string" && key.includes("/installed/"))
          throw new DOMException("full", "QuotaExceededError")
        await put(...args)
      })
      return cache
    })
    const cdn = fakeScanCdn()
    const { store: older } = setup({ cdn, storage })
    await downloadAll(older)
    const before = await older.load("jp", "rec")
    const stored = (await older.status("jp")).storedBytes
    const updatedBytes = new Uint8Array(RUNTIME.bytes + 1)
    const newer = createScanModelStore({
      caches: () => storage,
      fetcher: (url) =>
        RUNTIME.urls.includes(url) ? Promise.resolve(new Response(updatedBytes)) : cdn.fetcher(url),
      scanBase: () => SCAN_BASE,
      runtime: {
        ...RUNTIME,
        bytes: updatedBytes.length,
        sha256: createHash("sha256").update(updatedBytes).digest("hex"),
      },
    })
    failRecord = true
    expect(await failure(newer.download(WEBGPU, "jp", () => undefined))).toBe("quota")
    expect((await older.load("jp", "rec")).runtime).toEqual(before.runtime)
    expect((await newer.status("jp")).storedBytes).toBe(stored)
    failRecord = false
    await newer.download(WEBGPU, "jp", () => undefined)
    expect((await newer.load("jp", "rec")).runtime).toEqual(updatedBytes)
    expect((await newer.status("jp")).storedBytes).toBe(
      stored - RUNTIME.bytes + updatedBytes.length,
    )
  })

  it("refuses a runtime with the wrong size without switching CDNs", async () => {
    const cdn = fakeScanCdn()
    const store = createScanModelStore({
      caches: () => memoryCache(),
      fetcher: cdn.fetcher,
      scanBase: () => SCAN_BASE,
      runtime: { ...RUNTIME, bytes: RUNTIME.bytes + 1 },
    })
    expect(await failure(store.download(WEBGPU, "jp", () => undefined))).toBe("integrity")
    expect(cdn.requests.filter((url) => RUNTIME.urls.includes(url))).toHaveLength(1)
  })

  it("refuses a runtime whose bytes do not match the pinned hash, from any CDN", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    cdn.corruptRuntime()
    expect(await failure(store.download(WEBGPU, "jp", () => undefined))).toBe("integrity")
    const status = await store.status("jp")
    expect(status.parts[WEBGPU].state).toBe("missing")
    expect(status.storedBytes).toBe(0)
    // A bad file is not a reason to try another host: the mismatch is final.
    expect(cdn.requests.filter((url) => RUNTIME.urls.includes(url))).toHaveLength(1)
  })

  it("reports a full device as a quota failure", async () => {
    const { store } = setup({ storage: fullCache() })
    expect(await failure(store.download("det", "jp", () => undefined))).toBe("quota")
    expect(await failure(store.download(WEBGPU, "jp", () => undefined))).toBe("quota")
  })

  it("reports a lost connection as a network failure", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    await store.status("jp")
    cdn.setOffline(true)
    expect(await failure(store.download(WEBGPU, "jp", () => undefined))).toBe("network")
    expect(await failure(store.download("det", "jp", () => undefined))).toBe("network")
  })

  it("deletes one part or everything", async () => {
    const { store } = setup()
    await downloadAll(store)
    await store.remove("det")
    let status = await store.status("jp")
    expect(status.parts.det.state).toBe("missing")
    expect(status.parts.rec.state).toBe("ready")
    await expect(store.load("jp", "rec")).rejects.toThrow(ScanModelError)

    await store.remove("runtime-webgpu")
    expect((await store.status("jp")).parts[WEBGPU].state).toBe("missing")
    await store.download(WEBGPU, "jp", () => undefined)

    await store.remove("rec")
    status = await store.status("jp")
    expect(status.parts.rec.state).toBe("missing")
    expect(status.storedBytes).toBe(RUNTIME.bytes)

    await store.removeAll()
    expect((await store.status("jp")).storedBytes).toBe(0)
  })

  it("keeps scanning on the installed copy until the user updates to a newer publication", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    await downloadAll(store)
    cdn.publish(scanPublication({ rec: 2, dataVersion: "2026-11-01" }))

    const status = await store.status("jp")
    expect(status.parts.rec).toMatchObject({
      state: "update",
      version: 2,
      dataVersion: "2026-11-01",
    })
    expect(status.parts.det.state).toBe("ready")
    expect((await store.load("jp", "rec")).rec.model.version).toBe(1)

    const before = status.storedBytes
    await store.download("rec", "jp", () => undefined)
    const after = await store.status("jp")
    expect(after.parts.rec.state).toBe("ready")
    expect((await store.load("jp", "rec")).rec.model.version).toBe(2)
    // The old recogniser and its index are gone, not kept beside the new one.
    expect(after.storedBytes).toBeLessThan(before + after.parts.rec.bytes)
  })

  it("is not ready until the part's install record names the published files", async () => {
    const cdn = fakeScanCdn()
    const storage = memoryCache()
    const { store } = setup({ cdn, storage })
    await store.download("det", "jp", () => undefined)
    await (await storage.open("sve-scan-models-v1")).delete("/scan-models/installed/det.json")
    const status = await store.status("jp")
    expect(status.parts.det).toMatchObject({ state: "missing", missingBytes: 0 })
    cdn.requests.length = 0
    await store.download("det", "jp", () => undefined)
    expect(cdn.requests.filter((url) => url.includes("/models/"))).toEqual([])
    expect((await store.status("jp")).parts.det.state).toBe("ready")
  })

  it("updates and deletes the small cache without touching the large model or its indexes", async () => {
    const jp = DEFAULT_CARDS.slice(0, 2)
    const published = scanPublication({ small: 1, jp })
    // Two-card indexes share their scale file, so both recognisers keep a file with the same hash.
    expect(published.manifest.small?.index.jp.scale.file).toBe(
      published.manifest.index.jp.scale.file,
    )
    const cdn = fakeScanCdn(published)
    const { store } = setup({ cdn })
    await Promise.all([downloadAll(store), store.download("rec-small", "jp", () => undefined)])
    const large = await store.load("jp", "rec")
    expect((await store.load("jp", "rec-small")).rec.model.version).toBe(1)

    cdn.publish(scanPublication({ small: 2, jp }))
    const { parts } = await store.status("jp")
    expect(parts["rec-small"].state).toBe("update")
    expect(parts.rec.state).toBe("ready")
    await store.download("rec-small", "jp", () => undefined)
    expect((await store.load("jp", "rec-small")).rec.model.version).toBe(2)

    await store.remove("rec-small")
    await expect(store.load("jp", "rec-small")).rejects.toThrow(ScanModelError)
    expect(await store.load("jp", "rec")).toEqual(large)
  })

  it("adds the other edition's index without downloading the recogniser again", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    await downloadAll(store)
    const en = await store.status("en")
    expect(en.parts.rec.state).toBe("missing")
    expect(en.parts.rec.missingBytes).toBeLessThan(en.parts.rec.bytes)

    cdn.requests.length = 0
    await store.download("rec", "en", () => undefined)
    expect(cdn.requests.filter((url) => url.includes("/models/"))).toEqual([])
    expect((await store.load("en", "rec")).index.cards[0]?.name).toBe("en BP01-001")
    expect((await store.load("jp", "rec")).index.cards[0]?.name).toBe("jp BP01-001")
  })

  it("says when an edition has no published index", async () => {
    const { store } = setup({ cdn: fakeScanCdn(scanPublication({ en: null })) })
    expect((await store.status("en")).parts.rec).toEqual({
      state: "missing",
      bytes: 0,
      missingBytes: 0,
      installed: false,
      downloadable: false,
    })
    expect(await failure(store.download("rec", "en", () => undefined))).toBe("missing")
  })

  it("works from installed copies when the list cannot be read", async () => {
    const cdn = fakeScanCdn()
    const { store } = setup({ cdn })
    await downloadAll(store)
    cdn.setOffline(true)
    const status = await store.status("jp")
    expect(status.manifest).toBe("offline")
    expect(status.parts.rec).toMatchObject({ state: "ready", version: 1 })
    expect(await failure(store.download("det", "jp", () => undefined))).toBe("network")
  })

  it("asks for a site update when the list uses a format this site does not know", async () => {
    const { store } = setup({ cdn: fakeScanCdn(scanPublication({ format: 2 })) })
    expect((await store.status("jp")).manifest).toBe("unsupported")
    expect(await failure(store.download("det", "jp", () => undefined))).toBe("unsupported")
  })
})
