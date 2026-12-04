import { useEffect } from "react"

export const loadDecks = async () => ({
  Component: (await import("../pages/decks/DecksPage")).DecksPage,
})
export const loadRulesLayout = async () => ({
  Component: (await import("../pages/rules/RulesLayout")).RulesLayout,
})
export const loadRules = async () => ({
  Component: (await import("../pages/rules/ComprehensiveRulesPage")).ComprehensiveRulesPage,
})
export const loadAccount = async () => ({
  Component: (await import("../pages/account/AccountPage")).AccountPage,
})
export const loadSettings = async () => ({
  Component: (await import("../pages/account/SettingsPage")).SettingsPage,
})

// Vite rejects a failed import with the same object it put in the vite:preloadError payload.
const prefetchErrors = new WeakSet<object>()

async function prefetchRoutes(loaders: readonly (() => Promise<unknown>)[]): Promise<void> {
  await Promise.all(
    loaders.map((load) =>
      load().catch((error: unknown) => {
        if (typeof error === "object" && error !== null) prefetchErrors.add(error)
      }),
    ),
  )
}

// Vite dispatches the error before the import rejects. Wait one task for the prefetch's catch
// to record its rejection so the tab's one retry is still available when a navigation needs it.
export function reloadUnlessPrefetchError(
  payload: unknown,
  navigating: boolean,
  reload: () => void,
): void {
  setTimeout(() => {
    if (
      !navigating &&
      typeof payload === "object" &&
      payload !== null &&
      prefetchErrors.has(payload)
    )
      return
    reload()
  }, 0)
}

export function usePreloadNavRoutes() {
  useEffect(() => {
    if (typeof requestIdleCallback === "undefined") return
    let idle: number | undefined
    const observer = new PerformanceObserver((entries) => {
      if (!entries.getEntriesByName("sve-view-ready").length) return
      observer.disconnect()
      idle = requestIdleCallback(() => {
        if (!navigator.onLine) return
        void prefetchRoutes([loadDecks, loadRulesLayout, loadRules, loadAccount, loadSettings])
      })
    })
    observer.observe({ type: "mark", buffered: true })
    return () => {
      observer.disconnect()
      if (idle !== undefined) cancelIdleCallback(idle)
    }
  }, [])
}
