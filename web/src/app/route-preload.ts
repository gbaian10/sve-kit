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

export function usePreloadNavRoutes() {
  useEffect(() => {
    if (typeof requestIdleCallback === "undefined") return
    let idle: number | undefined
    const observer = new PerformanceObserver((entries) => {
      if (!entries.getEntriesByName("sve-view-ready").length) return
      observer.disconnect()
      idle = requestIdleCallback(() => {
        if (!navigator.onLine) return
        void Promise.allSettled([
          loadDecks(),
          loadRulesLayout(),
          loadRules(),
          loadAccount(),
          loadSettings(),
        ])
      })
    })
    observer.observe({ type: "mark", buffered: true })
    return () => {
      observer.disconnect()
      if (idle !== undefined) cancelIdleCallback(idle)
    }
  }, [])
}
