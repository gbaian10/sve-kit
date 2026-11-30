import { afterEach, beforeEach, expect, it, vi } from "vitest"

import { reloadOnceForChunkError } from "./chunk-reload"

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

it("retries once and lets a subsequent deployment recover in the same tab", async () => {
  const probe = vi.fn<typeof fetch>()
  vi.stubGlobal("fetch", probe)
  probe.mockResolvedValue(new Response(null, { status: 404 }))
  const reload = vi.fn()

  await Promise.all([
    reloadOnceForChunkError(entryA, reload, currentPage),
    reloadOnceForChunkError(entryA, reload, currentPage),
  ])
  expect(reload).toHaveBeenCalledOnce()

  probe.mockResolvedValue(new Response(null, { status: 200 }))
  await reloadOnceForChunkError(entryB, reload, currentPage)
  expect(reload).toHaveBeenCalledOnce()

  probe.mockResolvedValue(new Response(null, { status: 404 }))
  await reloadOnceForChunkError(entryB, reload, currentPage)
  expect(reload).toHaveBeenCalledTimes(2)
})

it("retries a failure on the current build only once", async () => {
  vi.stubGlobal("fetch", vi.fn<typeof fetch>().mockResolvedValue(new Response()))
  const reload = vi.fn()
  await reloadOnceForChunkError(entryA, reload, currentPage)
  await reloadOnceForChunkError(entryA, reload, currentPage)
  expect(reload).toHaveBeenCalledOnce()
})

it("leaves the load error in place while offline", async () => {
  const probe = vi.fn<typeof fetch>().mockResolvedValue(new Response())
  vi.stubGlobal("fetch", probe)
  const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false)
  const reload = vi.fn()

  await reloadOnceForChunkError(entryA, reload, currentPage)
  expect(reload).not.toHaveBeenCalled()

  online.mockReturnValue(true)
  await reloadOnceForChunkError(entryA, reload, currentPage)
  expect(reload).toHaveBeenCalledOnce()
})

it("leaves the load error in place if the retry cannot be recorded", async () => {
  vi.stubGlobal("fetch", vi.fn<typeof fetch>().mockResolvedValue(new Response()))
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage is unavailable", "QuotaExceededError")
  })
  const reload = vi.fn()
  await reloadOnceForChunkError(entryA, reload, currentPage)
  expect(reload).not.toHaveBeenCalled()
})

it("does not spend a retry after the reader leaves the failing page", async () => {
  vi.stubGlobal("fetch", vi.fn<typeof fetch>().mockResolvedValue(new Response()))
  const reload = vi.fn()

  await reloadOnceForChunkError(entryA, reload, () => false)
  expect(reload).not.toHaveBeenCalled()

  await reloadOnceForChunkError(entryA, reload, currentPage)
  expect(reload).toHaveBeenCalledOnce()
})
