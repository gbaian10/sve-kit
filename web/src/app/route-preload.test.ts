import { renderHook } from "@testing-library/react"
import { afterEach, expect, it, vi } from "vitest"

import { reloadUnlessPrefetchError, usePreloadNavRoutes } from "./route-preload"

const { prefetchError } = vi.hoisted(() => ({
  prefetchError: new Error("Failed to fetch dynamically imported module: DecksPage"),
}))

// Reading the export throws, so the prefetch rejects with this very object, as Vite's helper does.
vi.mock("../pages/decks/DecksPage", () => ({
  get DecksPage() {
    throw prefetchError
  },
}))
vi.mock("../pages/rules/RulesLayout", () => ({ RulesLayout: () => null }))
vi.mock("../pages/rules/ComprehensiveRulesPage", () => ({ ComprehensiveRulesPage: () => null }))
vi.mock("../pages/account/AccountPage", () => ({ AccountPage: () => null }))
vi.mock("../pages/account/SettingsPage", () => ({ SettingsPage: () => null }))

afterEach(() => {
  vi.unstubAllGlobals()
})

async function nextTask() {
  await new Promise((resolve) => setTimeout(resolve, 0))
}

it("reloads for a chunk error unless it is the idle prefetch's own", async () => {
  let ready: (() => void) | undefined
  vi.stubGlobal(
    "PerformanceObserver",
    class {
      constructor(callback: PerformanceObserverCallback) {
        ready = () => {
          callback(
            { getEntriesByName: () => [{}] } as unknown as PerformanceObserverEntryList,
            this as unknown as PerformanceObserver,
          )
        }
      }
      observe() {}
      disconnect() {}
    },
  )
  vi.stubGlobal("requestIdleCallback", (callback: () => void) => {
    callback()
    return 1
  })
  vi.stubGlobal("cancelIdleCallback", () => {})
  const reload = vi.fn()

  const { unmount } = renderHook(() => {
    usePreloadNavRoutes()
  })
  ready?.()
  // Vite dispatches the event before the import rejects.
  reloadUnlessPrefetchError(prefetchError, false, reload)
  await nextTask()
  expect(reload).not.toHaveBeenCalled()

  // Another on-demand import failing in the same window keeps the usual recovery.
  reloadUnlessPrefetchError(
    new Error("Failed to fetch dynamically imported module: x"),
    false,
    reload,
  )
  reloadUnlessPrefetchError("not an error", false, reload)
  await nextTask()
  expect(reload).toHaveBeenCalledTimes(2)

  // A navigation under way when the event fired is left to the usual recovery too.
  reloadUnlessPrefetchError(prefetchError, true, reload)
  await nextTask()
  expect(reload).toHaveBeenCalledTimes(3)
  unmount()
})
