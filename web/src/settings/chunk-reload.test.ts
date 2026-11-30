import { beforeEach, expect, it, vi } from "vitest"

import { reloadOnceForChunkError } from "./chunk-reload"

beforeEach(() => {
  sessionStorage.clear()
})

it("automatically reloads only once in a tab", () => {
  const reload = vi.fn()
  reloadOnceForChunkError(reload)
  expect(reload).toHaveBeenCalledOnce()
  reloadOnceForChunkError(reload)
  expect(reload).toHaveBeenCalledOnce()
})

it("leaves the load error in place if the retry cannot be recorded", () => {
  const setItem = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage is unavailable", "QuotaExceededError")
  })
  try {
    const reload = vi.fn()
    reloadOnceForChunkError(reload)
    expect(reload).not.toHaveBeenCalled()
  } finally {
    setItem.mockRestore()
  }
})
