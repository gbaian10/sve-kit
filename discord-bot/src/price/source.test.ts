import { createHash } from "node:crypto"
import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

import { afterAll, afterEach, beforeAll, describe, expect, it, mock, vi } from "bun:test"

import { type PriceCacheReport, type PriceTiming, privatePriceReader } from "./source"

// The source of quotes is a setting: these tests name a made-up site and a made-up credential,
// and answer its requests themselves.

const ORIGIN = "https://prices.invalid"
let dir: string
let accessFile: string

beforeAll(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "svekit-bot-prices-"))
  accessFile = path.join(dir, "access.env")
  await writeFile(accessFile, "SAMPLE_CLIENT_ID=made-up-id\nSAMPLE_CLIENT_SECRET=made-up-secret\n")
})
afterAll(async () => {
  await rm(dir, { recursive: true, force: true })
})
afterEach(() => {
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

const INDEX = {
  format: "sve-price/index@1",
  generation: 1,
  catalog_data_version: "20260101T000000Z-0001",
  shops: `v1/shops.${"0".repeat(64)}.json`,
  shop_status: {},
  families: {},
}

/** Answers every request with one status and body, and keeps what was asked. */
function answering(status: number, body: unknown = {}) {
  const fetched = mock((_url: string, _init?: RequestInit) =>
    Promise.resolve(new Response(status === 304 ? null : JSON.stringify(body), { status })),
  )
  vi.stubGlobal("fetch", fetched)
  return fetched
}

describe("reading the private quotes", () => {
  it("asks the site the settings name, with the credential of the file they name", async () => {
    const fetched = answering(200, INDEX)
    const prices = await privatePriceReader({ origin: ORIGIN, accessFile })(undefined)
    expect(prices).toMatchObject({ book: { index: { generation: 1 }, printings: {} } })
    const [url, init] = fetched.mock.calls[0] ?? []
    expect(url?.startsWith(`${ORIGIN}/`)).toBe(true)
    expect(init?.headers).toMatchObject({
      "CF-Access-Client-Id": "made-up-id",
      "CF-Access-Client-Secret": "made-up-secret",
    })
    // A sign-in page is not followed: it would be read as the answer.
    expect(init?.redirect).toBe("manual")
  })

  it("says why it could not, by kind alone", async () => {
    const source = { origin: ORIGIN, accessFile }
    const failure = async (status: number, body?: unknown) => {
      answering(status, body)
      return privatePriceReader(source)(undefined)
    }
    expect(await failure(403)).toEqual({ failure: "access" })
    expect(await failure(302)).toEqual({ failure: "access" })
    expect(await failure(304)).toEqual({ failure: "access" })
    expect(await failure(404)).toEqual({ failure: "missing" })
    expect(await failure(500)).toEqual({ failure: "http" })
    expect(await failure(200, { not: "an index" })).toEqual({ failure: "invalid" })
    vi.stubGlobal("fetch", () => Promise.reject(new Error("offline")))
    expect(await privatePriceReader(source)(undefined)).toEqual({ failure: "network" })
  })

  it("asks nothing without a credential it can read", async () => {
    const fetched = answering(200, INDEX)
    const missing = path.join(dir, "no-such-file.env")
    expect(await privatePriceReader({ origin: ORIGIN, accessFile: missing })(undefined)).toEqual({
      failure: "credentials",
    })
    expect(fetched).not.toHaveBeenCalled()
  })
})

// The files of a made-up site: content-addressed names, and padding to give them a size.
const SHOPS_A = `v1/shops.${"a".repeat(64)}.json`
const SHOPS_B = `v1/shops.${"b".repeat(64)}.json`
const latestKey = (family: string, digit: string) => `v1/latest/${family}.${digit.repeat(64)}.json`
const shopsFile = (pad = 0) => ({ format: "sve-price/shops@1", shops: {}, pad: "x".repeat(pad) })
const latestFile = (family: string, pad = 0) => ({
  format: "sve-price/latest@1",
  owner: family,
  printings: {},
  pad: "x".repeat(pad),
})
const indexOf = (shops: string, latest: Record<string, string>) => ({
  ...INDEX,
  shops,
  families: Object.fromEntries(
    Object.entries(latest).map(([family, key]) => [family, { latest: key, history: {} }]),
  ),
})
const sizeOf = (body: unknown) => new TextEncoder().encode(JSON.stringify(body)).byteLength

/** Holds responses so the tests can control which lookups overlap. */
function site(files: Map<string, unknown>) {
  const asked: string[] = []
  const failing = new Set<string>()
  let held: { key: string | undefined; arrived: () => void; until: Promise<void> } | undefined
  const fetched = mock(async (url: string, init?: RequestInit) => {
    const key = url.slice(`${ORIGIN}/prices-private/`.length)
    asked.push(key)
    if (held && (held.key === undefined || held.key === key)) {
      held.arrived()
      await held.until
    }
    if (failing.has(key)) return new Response("{}", { status: 500 })
    const body = files.get(key)
    if (body === undefined) return new Response(null, { status: 404 })
    const text = JSON.stringify(body)
    const etag = `"${createHash("sha256").update(text).digest("hex")}"`
    const condition = (init?.headers as Record<string, string> | undefined)?.["If-None-Match"]
    if (condition === etag) return new Response(null, { status: 304, headers: { ETag: etag } })
    return new Response(text, { status: 200, headers: { ETag: etag } })
  })
  vi.stubGlobal("fetch", fetched)
  return {
    asked,
    fetched,
    fail: (key: string) => failing.add(key),
    heal: (key: string) => failing.delete(key),
    hold: (key?: string) => {
      const started = Promise.withResolvers<undefined>()
      const finished = Promise.withResolvers<undefined>()
      held = {
        key,
        arrived: () => {
          started.resolve(undefined)
        },
        until: finished.promise,
      }
      return {
        started: started.promise,
        release: () => {
          held = undefined
          finished.resolve(undefined)
        },
      }
    },
  }
}

/** Keeps how each stage came by its file, as `stage:via`. */
function vias() {
  const seen: string[] = []
  const timing: PriceTiming = (stage, _ms, _bytes, via) => {
    if (via !== undefined) seen.push(`${stage}:${via}`)
  }
  return { seen, timing }
}

describe("holding the quotes in memory", () => {
  const source = () => ({ origin: ORIGIN, accessFile })
  const BP01 = latestKey("bp01", "1")

  it("reads each file once while the index is young, then only revalidates the index", async () => {
    vi.useFakeTimers({ toFake: ["Date"] })
    vi.setSystemTime(1_000_000)
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source())
    const first = await read("bp01")
    expect(first).toMatchObject({ checkedAt: 1_000_000, book: { index: { shops: SHOPS_A } } })
    vi.advanceTimersByTime(59_999)
    const { seen, timing } = vias()
    // The time shown is when the site gave the index, not when someone asked.
    expect(await read("bp01", timing)).toMatchObject({ checkedAt: 1_000_000 })
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    expect(seen).toEqual(["index:cached", "shops:cached", "latest:cached"])

    vi.advanceTimersByTime(1)
    const again = vias()
    expect(await read("bp01", again.timing)).toMatchObject({ checkedAt: 1_060_000 })
    // Only the index is asked for again, with its ETag; the site says it is unchanged.
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, "v1/index.json"])
    const [, init] = remote.fetched.mock.calls[3] ?? []
    expect(init?.headers).toHaveProperty("If-None-Match")
    expect(again.seen).toEqual(["index:revalidated", "shops:cached", "latest:cached"])
    vi.advanceTimersByTime(30_000)
    await read("bp01")
    expect(remote.asked).toHaveLength(4)
  })

  it("reads the files a new index names and lets go of the ones it no longer names", async () => {
    vi.useFakeTimers({ toFake: ["Date"] })
    vi.setSystemTime(0)
    const BP01_NEW = latestKey("bp01", "2")
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
      [SHOPS_B, shopsFile(1)],
      [BP01_NEW, latestFile("bp01", 1)],
    ])
    const remote = site(files)
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), {
      indexTtlMs: 60_000,
      report: (state) => reports.push(state),
    })
    await read("bp01")
    files.set("v1/index.json", indexOf(SHOPS_B, { bp01: BP01_NEW }))
    vi.advanceTimersByTime(60_000)
    const { seen, timing } = vias()
    expect(await read("bp01", timing)).toMatchObject({
      checkedAt: 60_000,
      book: { index: { shops: SHOPS_B } },
    })
    expect(remote.asked.slice(3)).toEqual(["v1/index.json", SHOPS_B, BP01_NEW])
    expect(seen).toEqual(["index:fetched", "shops:fetched", "latest:fetched"])
    // The old files went as soon as the new index came, before the new files were read.
    expect(reports[0]).toMatchObject({ files: 0, bytes: 0, droppedUnlisted: 2, droppedLru: 0 })
  })

  it("lets the least recently used file go when the bytes are over the limit", async () => {
    const families = { a: latestKey("a", "1"), b: latestKey("b", "2"), c: latestKey("c", "3") }
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, families)],
      [SHOPS_A, shopsFile()],
      [families.a, latestFile("a", 1000)],
      [families.b, latestFile("b", 1000)],
      [families.c, latestFile("c", 1000)],
    ])
    const latestBytes = sizeOf(files.get(families.a))
    const room = sizeOf(files.get(SHOPS_A)) + 2 * latestBytes
    const remote = site(files)
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), {
      maxBytes: room,
      report: (state) => reports.push(state),
    })
    for (const family of ["a", "b", "a", "c"]) await read(family)
    // b was used least recently: c pushed it out, and a stays.
    expect(reports).toEqual([
      expect.objectContaining({ files: 3, bytes: room, droppedLru: 1, droppedUnlisted: 0 }),
    ])
    const before = remote.asked.length
    await read("a")
    expect(remote.asked).toHaveLength(before)
    await read("b")
    expect(remote.asked.slice(before)).toEqual([families.b])
  })

  it("keeps only 256 files even when their combined bytes fit", async () => {
    const files = new Map<string, unknown>([[SHOPS_A, shopsFile()]])
    const families: Record<string, string> = {}
    for (let i = 0; i < 256; i++) {
      const family = `family${String(i)}`
      const key = latestKey(family, "1")
      families[family] = key
      files.set(key, latestFile(family))
    }
    files.set("v1/index.json", indexOf(SHOPS_A, families))
    const remote = site(files)
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), { report: (state) => reports.push(state) })
    for (const family of Object.keys(families).slice(0, 255)) await read(family)
    await read("family0")
    await read("family255")
    expect(reports.at(-1)).toMatchObject({ files: 256, droppedLru: 1 })
    const before = remote.asked.length
    await read("family0")
    await read("family1")
    const evicted = families["family1"]
    if (evicted === undefined) throw new Error("missing family index entry")
    expect(remote.asked.slice(before)).toEqual([evicted])
  })

  it("uses a file over half the limit without holding it", async () => {
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01", 1000)],
    ])
    const remote = site(files)
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), {
      maxBytes: 2 * sizeOf(files.get(BP01)) - 1,
      report: (state) => reports.push(state),
    })
    expect(await read("bp01")).toHaveProperty("book")
    expect(await read("bp01")).toHaveProperty("book")
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, BP01])
    expect(reports.at(-1)).toMatchObject({ files: 1, tooLarge: 1 })
  })

  it("asks once for a file several look-ups want at the same time", async () => {
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source())
    const held = remote.hold()
    const first = vias()
    const second = vias()
    const access = Promise.withResolvers<undefined>()
    const onePending = read("bp01", first.timing)
    await held.started
    const twoPending = read("bp01", (stage, ms, bytes, via) => {
      if (stage === "access") access.resolve(undefined)
      second.timing(stage, ms, bytes, via)
    })
    await access.promise
    held.release()
    const [one, two] = await Promise.all([onePending, twoPending])
    expect(one).toEqual(two)
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    expect([...first.seen, ...second.seen].filter((seen) => seen.endsWith(":joined"))).toEqual([
      "index:joined",
      "shops:joined",
      "latest:joined",
    ])
  })

  it("holds no failure: the next look-up asks again", async () => {
    vi.useFakeTimers({ toFake: ["Date"] })
    vi.setSystemTime(0)
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source(), { indexTtlMs: 60_000 })
    remote.fail(BP01)
    const held = remote.hold(BP01)
    const first = read("bp01")
    await held.started
    const indexRead = Promise.withResolvers<undefined>()
    const timing = mock<PriceTiming>((stage) => {
      // Let the lookup resume from its cached index before releasing the pending download.
      if (stage === "index")
        queueMicrotask(() => {
          indexRead.resolve(undefined)
        })
    })
    const second = read("bp01", timing)
    await indexRead.promise
    held.release()
    expect(await Promise.all([first, second])).toEqual([{ failure: "http" }, { failure: "http" }])
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    expect(timing).toHaveBeenCalledWith("latest", expect.any(Number), undefined, "joined")
    remote.heal(BP01)
    expect(await read("bp01")).toHaveProperty("book")
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, BP01])

    // An index past its time that cannot be read again is not used in its place.
    vi.advanceTimersByTime(60_000)
    remote.fail("v1/index.json")
    expect(await read("bp01")).toEqual({ failure: "http" })
    remote.heal("v1/index.json")
    expect(await read("bp01")).toMatchObject({ checkedAt: 60_000 })
  })

  it("primes the index and refreshes it before expiry without lookups", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    vi.setSystemTime(0)
    const key = "v1/index.json"
    const files = new Map<string, unknown>([[key, INDEX]])
    const remote = site(files)
    const startup = remote.hold(key)
    const read = privatePriceReader(source(), { refreshIndex: true })
    await vi.advanceTimersByTimeAsync(1)
    await startup.started
    startup.release()
    expect(await read(undefined)).toMatchObject({ book: { index: { generation: 1 } } })

    files.set(key, { ...INDEX, generation: 2 })
    const refresh = remote.hold(key)
    await vi.advanceTimersByTimeAsync(59_000)
    await refresh.started
    const cached = vias()
    expect(await read(undefined, cached.timing)).toMatchObject({
      book: { index: { generation: 1 } },
    })
    expect(cached.seen).toEqual(["index:cached"])

    // Expired lookups wait on the same request if the early refresh is still pending.
    await vi.advanceTimersByTimeAsync(1_001)
    const opened = Promise.withResolvers<undefined>()
    const joined = vias()
    const next = read(undefined, (...args) => {
      if (args[0] === "access")
        queueMicrotask(() => {
          opened.resolve(undefined)
        })
      joined.timing(...args)
    })
    await opened.promise
    refresh.release()
    expect(await next).toMatchObject({ book: { index: { generation: 2 } } })
    expect(joined.seen).toEqual(["index:joined"])
    expect(remote.asked).toEqual([key, key])
    expect(await read(undefined)).toMatchObject({ book: { index: { generation: 2 } } })
  })

  it("keeps a fresh index on refresh failure and retries expired lookups", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    vi.setSystemTime(0)
    const key = "v1/index.json"
    const files = new Map<string, unknown>([[key, INDEX]])
    const remote = site(files)
    const read = privatePriceReader(source(), { refreshIndex: true })
    const first = await read(undefined)
    remote.fail(key)
    const refresh = remote.hold(key)
    await vi.advanceTimersByTimeAsync(59_000)
    await refresh.started
    expect(await read(undefined)).toEqual(first)
    refresh.release()

    await vi.advanceTimersByTimeAsync(1_001)
    expect(await read(undefined)).toEqual({ failure: "http" })
    remote.heal(key)
    expect(await read(undefined)).toMatchObject({ checkedAt: 60_001 })
    expect(remote.asked).toEqual([key, key, key, key])
  })

  it("recovers from a failed refresh without a lookup and continues revalidating", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    vi.setSystemTime(0)
    const key = "v1/index.json"
    const remote = site(new Map([[key, INDEX]]))
    const read = privatePriceReader(source(), { indexTtlMs: 1000, refreshIndex: true })
    expect(await read(undefined)).toMatchObject({ checkedAt: 0 })

    remote.fail(key)
    const failure = remote.hold(key)
    await vi.advanceTimersByTimeAsync(500)
    await failure.started
    failure.release()
    await vi.advanceTimersByTimeAsync(1)

    remote.heal(key)
    const retry = remote.hold(key)
    await vi.advanceTimersByTimeAsync(1000)
    await retry.started
    retry.release()
    await vi.advanceTimersByTimeAsync(1)

    const next = remote.hold(key)
    await vi.advanceTimersByTimeAsync(500)
    await next.started
    next.release()
    await vi.advanceTimersByTimeAsync(0)
    const result = vias()
    expect(await read(undefined, result.timing)).toMatchObject({ checkedAt: Date.now() })
    expect(result.seen).toEqual(["index:cached"])
    expect(remote.asked).toEqual([key, key, key, key])
    const initialEtag = `"${createHash("sha256").update(JSON.stringify(INDEX)).digest("hex")}"`
    for (const [, init] of remote.fetched.mock.calls.slice(-2))
      expect(new Headers(init?.headers).get("If-None-Match")).toBe(initialEtag)
  })

  it("revalidates on demand only when the index TTL is zero", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    vi.setSystemTime(0)
    const key = "v1/index.json"
    const remote = site(new Map([[key, INDEX]]))
    const read = privatePriceReader(source(), { indexTtlMs: 0, refreshIndex: true })
    const result = vias()
    await vi.advanceTimersByTimeAsync(60_000)
    await read(undefined, result.timing)
    await vi.advanceTimersByTimeAsync(60_000)
    await read(undefined, result.timing)
    expect(remote.asked).toEqual([key, key])
    expect(result.seen).toEqual(["index:fetched", "index:revalidated"])
  })

  it.each(["before joining", "while waiting"])("uses the credential rotated %s", async (when) => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    vi.setSystemTime(0)
    const rotating = path.join(dir, "rotating.env")
    const credential = (secret: string) =>
      `SAMPLE_CLIENT_ID=made-up-id\nSAMPLE_CLIENT_SECRET=${secret}\n`
    await writeFile(rotating, credential("first"))
    const started = Promise.withResolvers<undefined>()
    const reject = Promise.withResolvers<Response>()
    const fetch = mock((url: string, init: RequestInit) => {
      const headers = new Headers(init.headers)
      const secret = headers.get("CF-Access-Client-Secret")
      if (url.endsWith(SHOPS_A) || url.endsWith(BP01)) {
        if (secret !== "second") return Promise.resolve(new Response(null, { status: 403 }))
        return Promise.resolve(
          new Response(JSON.stringify(url.endsWith(SHOPS_A) ? shopsFile() : latestFile("bp01"))),
        )
      }
      if (!headers.has("If-None-Match")) {
        return Promise.resolve(
          new Response(JSON.stringify(indexOf(SHOPS_A, { bp01: BP01 })), {
            headers: { ETag: '"index"' },
          }),
        )
      }
      if (secret === "first") {
        started.resolve(undefined)
        return reject.promise
      }
      return Promise.resolve(new Response(null, { status: 304 }))
    })
    vi.stubGlobal("fetch", fetch)
    const read = privatePriceReader(
      { origin: ORIGIN, accessFile: rotating },
      { refreshIndex: true },
    )
    expect(await read(undefined)).toMatchObject({ checkedAt: 0 })
    await vi.advanceTimersByTimeAsync(59_000)
    await started.promise
    if (when === "before joining") await writeFile(rotating, credential("second"))

    await vi.advanceTimersByTimeAsync(1_001)
    const joined = vias()
    const lookups = [joined.timing, undefined].map((timing) => {
      const opened = Promise.withResolvers<undefined>()
      const result = read("bp01", (...args) => {
        if (args[0] === "access")
          queueMicrotask(() => {
            opened.resolve(undefined)
          })
        timing?.(...args)
      })
      return { result, opened: opened.promise }
    })
    await Promise.all(lookups.map(({ opened }) => opened))
    if (when === "while waiting") await writeFile(rotating, credential("second"))
    reject.resolve(new Response(null, { status: 403 }))
    for (const { result } of lookups) expect(await result).toMatchObject({ checkedAt: 60_001 })
    expect(joined.seen).toContain("index:joined")
    const rotatedRevalidations = fetch.mock.calls.filter(([, init]) => {
      const headers = new Headers(init.headers)
      return headers.has("If-None-Match") && headers.get("CF-Access-Client-Secret") === "second"
    })
    expect(rotatedRevalidations).toHaveLength(1)
  })

  it("does not keep a file whose download finishes after the index stops naming it", async () => {
    vi.useFakeTimers({ toFake: ["Date"] })
    vi.setSystemTime(0)
    const indexKey = "v1/index.json"
    const files = new Map<string, unknown>([
      [indexKey, indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source(), { indexTtlMs: 1_000 })
    const held = remote.hold(BP01)
    const pending = read("bp01")
    await held.started
    vi.advanceTimersByTime(1_000)
    files.set(indexKey, indexOf(SHOPS_A, {}))
    expect(await read(undefined)).toMatchObject({ checkedAt: 1_000 })
    held.release()
    expect(await pending).toMatchObject({ checkedAt: 0, book: { printings: {} } })

    vi.advanceTimersByTime(1_000)
    files.set(indexKey, indexOf(SHOPS_A, { bp01: BP01 }))
    const before = remote.asked.length
    expect(await read("bp01")).toMatchObject({ checkedAt: 2_000, book: { printings: {} } })
    expect(remote.asked.slice(before)).toEqual([indexKey, BP01])
  })

  it("reports the bytes of an invalid download and retries it on the next lookup", async () => {
    const badLatest = { format: "sve-price/latest@1", owner: "another-family", printings: {} }
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, badLatest],
    ])
    const remote = site(files)
    const read = privatePriceReader(source())
    const timing = mock<PriceTiming>()
    expect(await read("bp01", timing)).toEqual({ failure: "invalid" })
    expect(timing).toHaveBeenCalledWith("latest", expect.any(Number), sizeOf(badLatest), "fetched")
    files.set(BP01, latestFile("bp01"))
    expect(await read("bp01")).toHaveProperty("book")
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, BP01])
  })

  it("reports cache occupancy every 100 lookups", async () => {
    site(new Map<string, unknown>([["v1/index.json", indexOf(SHOPS_A, {})]]))
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), {
      report: (state) => reports.push(state),
    })
    for (let i = 0; i < 201; i++) await read(undefined)
    expect(reports.map((state) => state.lookups)).toEqual([100, 200])
  })
})
