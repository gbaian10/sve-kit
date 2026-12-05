import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest"

import { loadPrivatePrices } from "./source"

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
    const prices = await loadPrivatePrices({ origin: ORIGIN, accessFile }, undefined)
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
      return loadPrivatePrices(source, undefined)
    }
    expect(await failure(403)).toEqual({ failure: "access" })
    expect(await failure(302)).toEqual({ failure: "access" })
    expect(await failure(404)).toEqual({ failure: "missing" })
    expect(await failure(500)).toEqual({ failure: "http" })
    expect(await failure(200, { not: "an index" })).toEqual({ failure: "invalid" })
    vi.stubGlobal("fetch", () => Promise.reject(new Error("offline")))
    expect(await loadPrivatePrices(source, undefined)).toEqual({ failure: "network" })
  })

  it("asks nothing without a credential it can read", async () => {
    const fetched = answering(200, INDEX)
    const missing = path.join(dir, "no-such-file.env")
    expect(await loadPrivatePrices({ origin: ORIGIN, accessFile: missing }, undefined)).toEqual({
      failure: "credentials",
    })
    expect(fetched).not.toHaveBeenCalled()
  })
})
