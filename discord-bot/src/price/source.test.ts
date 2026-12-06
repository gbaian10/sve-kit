import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { createHash } from "node:crypto"
import path from "node:path"
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest"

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
  const fetched = vi.fn((_url: string, _init?: RequestInit) =>
    Promise.resolve(new Response(JSON.stringify(body), { status })),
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

/**
 * A made-up site serving `files` by key, with an ETag on each that an `If-None-Match` matches.
 * `hold` keeps every answer back until `release` is called; `fail` answers one key with a 500.
 */
function site(files: Map<string, unknown>) {
  const asked: string[] = []
  const failing = new Set<string>()
  let held: Promise<void> | null = null
  let release = () => undefined as void
  const fetched = vi.fn(async (url: string, init?: RequestInit) => {
    const key = url.slice(`${ORIGIN}/prices-private/`.length)
    asked.push(key)
    if (held !== null) await held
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
    hold: () => {
      held = new Promise((resolve) => {
        release = () => {
          held = null
          resolve()
        }
      })
    },
    release: () => {
      release()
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
    let clock = 1_000_000
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source(), { indexTtlMs: 60_000, now: () => clock })
    const first = await read("bp01")
    expect(first).toMatchObject({ checkedAt: 1_000_000, book: { index: { shops: SHOPS_A } } })
    clock += 59_999
    const { seen, timing } = vias()
    // The time shown is when the site gave the index, not when someone asked.
    expect(await read("bp01", timing)).toMatchObject({ checkedAt: 1_000_000 })
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    expect(seen).toEqual(["index:cached", "shops:cached", "latest:cached"])

    clock += 1
    const again = vias()
    expect(await read("bp01", again.timing)).toMatchObject({ checkedAt: 1_060_000 })
    // Only the index is asked for again, with its ETag; the site says it is unchanged.
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, "v1/index.json"])
    const [, init] = remote.fetched.mock.calls[3] ?? []
    expect(init?.headers).toHaveProperty("If-None-Match")
    expect(again.seen).toEqual(["index:revalidated", "shops:cached", "latest:cached"])
    clock += 30_000
    await read("bp01")
    expect(remote.asked).toHaveLength(4)
  })

  it("reads the files a new index names and lets go of the ones it no longer names", async () => {
    let clock = 0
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
      now: () => clock,
      report: (state) => reports.push(state),
    })
    await read("bp01")
    files.set("v1/index.json", indexOf(SHOPS_B, { bp01: BP01_NEW }))
    clock = 60_000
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

  it("lets the least recently used files go when the bytes or the count are over the limit", async () => {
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
    expect(remote.asked.length).toBe(before)
    await read("b")
    expect(remote.asked.slice(before)).toEqual([families.b])

    // A count limit lets go of the oldest file the same way, however small the files are.
    const counted = site(files)
    const byCount = privatePriceReader(source(), { maxFiles: 2 })
    await byCount("a")
    await byCount("b")
    await byCount("a")
    expect(counted.asked).toEqual(["v1/index.json", SHOPS_A, families.a, families.b, families.a])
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
    remote.hold()
    const first = vias()
    const second = vias()
    const both = Promise.all([read("bp01", first.timing), read("bp01", second.timing)])
    await vi.waitFor(() => {
      expect(remote.asked).toHaveLength(1)
    })
    remote.release()
    const [one, two] = await both
    expect(one).toEqual(two)
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    expect([...first.seen, ...second.seen].filter((seen) => seen.endsWith(":joined"))).toEqual([
      "index:joined",
      "shops:joined",
      "latest:joined",
    ])
  })

  it("holds no failure: the next look-up asks again", async () => {
    let clock = 0
    const files = new Map<string, unknown>([
      ["v1/index.json", indexOf(SHOPS_A, { bp01: BP01 })],
      [SHOPS_A, shopsFile()],
      [BP01, latestFile("bp01")],
    ])
    const remote = site(files)
    const read = privatePriceReader(source(), { indexTtlMs: 60_000, now: () => clock })
    remote.fail(BP01)
    remote.hold()
    // Look-ups waiting on a failing download all get its failure...
    const both = Promise.all([read("bp01"), read("bp01")])
    await vi.waitFor(() => {
      expect(remote.asked).toHaveLength(1)
    })
    remote.release()
    expect(await both).toEqual([{ failure: "http" }, { failure: "http" }])
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01])
    // ...and the next one asks again.
    remote.heal(BP01)
    expect(await read("bp01")).toHaveProperty("book")
    expect(remote.asked).toEqual(["v1/index.json", SHOPS_A, BP01, BP01])

    // An index past its time that cannot be read again is not used in its place.
    clock = 60_000
    remote.fail("v1/index.json")
    expect(await read("bp01")).toEqual({ failure: "http" })
    remote.heal("v1/index.json")
    expect(await read("bp01")).toMatchObject({ checkedAt: 60_000 })
  })

  it("reports how full it is every so many look-ups", async () => {
    site(new Map<string, unknown>([["v1/index.json", indexOf(SHOPS_A, {})]]))
    const reports: PriceCacheReport[] = []
    const read = privatePriceReader(source(), {
      reportEvery: 2,
      report: (state) => reports.push(state),
    })
    for (let i = 0; i < 5; i++) await read(undefined)
    expect(reports.map((state) => state.lookups)).toEqual([2, 4])
  })
})
