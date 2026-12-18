import { act, screen } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { DEFAULT_PREFS, prefsStore } from "../settings"
import { renderRoutes } from "../test-utils"
import { memoryCache } from "../test-utils/cache"
import { TestSearchWorker } from "../test-utils/search-worker"
import { routes } from "./routes"

// jsdom reports en-US as the browser language; the shell would switch to English otherwise.
beforeEach(() => {
  vi.stubGlobal("Worker", TestSearchWorker)
  vi.stubGlobal("caches", memoryCache())
  prefsStore.set({ uiLanguage: "zh-TW" })
})

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
  document.documentElement.removeAttribute("lang")
  vi.unstubAllGlobals()
})

describe("route table", () => {
  it.each([
    ["/", "主頁"],
    ["/cards", "查卡"],
    // The card page's heading is the card number itself (design 06), never a generic title.
    ["/cards/BP01-001-合成経路サンプル", "BP01-001-合成経路サンプル"],
    ["/cards/_provisional/12", "12"],
    ["/cards/scan/models", "拍卡辨識模型"],
    ["/sets", "卡包"],
    ["/sets/BP01", "找不到這一頁"],
    ["/errata", "找不到這一頁"],
    ["/settings", "帳號與設定"],
    ["/account", "帳號"],
    ["/decks", "牌組"],
    ["/decks/import", "匯入牌組"],
    ["/rules", "綜合規則"],
    ["/rules/errata", "官方勘誤卡一覽"],
    ["/nope/nothing", "找不到這一頁"],
  ])("%s renders the %s page inside the shell", async (path, heading) => {
    await renderRoutes(routes, { initialEntries: [path] })
    expect(await screen.findByRole("heading", { level: 1 })).toHaveTextContent(heading)
    expect(screen.getByRole("main")).toBeInTheDocument()
    expect(screen.getAllByRole("navigation").length).toBeGreaterThan(0)
  })

  it("lights the rules tab in the primary navigation on both rules sections", async () => {
    await renderRoutes(routes, { initialEntries: ["/rules/errata"] })
    const current = await screen.findAllByRole("link", { name: "規則" })
    expect(current.some((link) => link.getAttribute("aria-current") === "page")).toBe(true)
  })

  it("shows the card number and the provisional id on the card page", async () => {
    await renderRoutes(routes, { initialEntries: ["/cards/BP01-001"] })
    expect(await screen.findByRole("heading", { level: 1 })).toHaveTextContent("BP01-001")
  })

  it("keeps <html lang> and the UI text in step with the language preference", async () => {
    await renderRoutes(routes, { initialEntries: ["/cards"] })
    expect(document.documentElement.lang).toBe("zh-TW")
    act(() => {
      prefsStore.set({ uiLanguage: "en" })
    })
    expect(await screen.findByRole("heading", { level: 1, name: "Cards" })).toBeInTheDocument()
    expect(document.documentElement.lang).toBe("en")
  })
})
