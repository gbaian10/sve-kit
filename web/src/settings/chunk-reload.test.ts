import { afterEach, beforeEach, expect, it, vi } from "vitest"

import { recoverFromChunkError } from "./chunk-reload"

beforeEach(() => {
  sessionStorage.clear()
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

const entryA = "https://example.com/assets/index-aaaaaaaa.js"
const entryB = "https://example.com/assets/index-bbbbbbbb.js"
const currentPage = () => true
const reload = { reload: true, report: false }
const leave = { reload: false, report: true }

function probe(status: number) {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockImplementation(() => Promise.resolve(new Response(null, { status })))
  vi.stubGlobal("fetch", fetcher)
  return fetcher
}

it("reloads silently once per retired entry and lets a later deployment recover", async () => {
  probe(404)
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(reload)
  // The reloaded page still ran the retired build: reloading again would loop.
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(leave)

  probe(200)
  await expect(recoverFromChunkError(entryB, currentPage)).resolves.toEqual(leave)
  probe(404)
  await expect(recoverFromChunkError(entryB, currentPage)).resolves.toEqual(reload)
})

it("recovers a tab restored onto a retired build after an earlier retry on the current one", async () => {
  // A restored tab keeps its session storage, so earlier recoveries are still recorded.
  sessionStorage.setItem("sve-kit:chunk-reloaded", "current")
  probe(404)
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(reload)
})

it("retries a failure on the current build once and reports it", async () => {
  probe(200)
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual({
    reload: true,
    report: true,
  })
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(leave)
})

it("leaves and reports the load error while offline", async () => {
  const fetcher = probe(200)
  const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false)

  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(leave)
  expect(fetcher).not.toHaveBeenCalled()

  online.mockReturnValue(true)
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toMatchObject({ reload: true })
})

it("leaves and reports the load error if the build cannot be checked", async () => {
  vi.stubGlobal("fetch", vi.fn<typeof fetch>().mockRejectedValue(new TypeError("Failed to fetch")))
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(leave)
})

it("leaves and reports the load error if the retry cannot be recorded", async () => {
  probe(404)
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage is unavailable", "QuotaExceededError")
  })
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(leave)
})

it("does not spend a retry after the reader leaves the failing page", async () => {
  probe(404)
  await expect(recoverFromChunkError(entryA, () => false)).resolves.toEqual({
    reload: false,
    report: false,
  })
  await expect(recoverFromChunkError(entryA, currentPage)).resolves.toEqual(reload)

  probe(200)
  await expect(recoverFromChunkError(entryB, () => false)).resolves.toEqual(leave)
})
