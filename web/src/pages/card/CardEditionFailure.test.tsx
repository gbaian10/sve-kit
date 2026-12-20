import { act, screen, waitFor, within } from "@testing-library/react"
import { afterEach, expect, it, vi } from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { routes } from "../../app/routes"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { TestAppWorker } from "../../test-utils/app-workers"

const built = await buildSnapshot({ encodeImage: () => Promise.resolve(new Uint8Array([1])) })

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
  vi.unstubAllGlobals()
})

// Standalone card clients live per root and edition for the session, so this file starts with an
// edition nothing has loaded yet.
it("drops the previous card when the destination edition cannot load", async () => {
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => Promise.resolve(),
  })
  vi.stubGlobal("Worker", TestAppWorker)
  let online = true
  vi.stubGlobal("fetch", (input: string | URL | Request) => {
    if (!online) return Promise.reject(new TypeError("offline"))
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const data = built.files.get(url.replace(/^.*\/cdn\//u, ""))
    return Promise.resolve(
      data ? new Response(data.slice().buffer) : new Response(null, { status: 404 }),
    )
  })
  prefsStore.set({ uiLanguage: "zh-TW" })
  const { router } = await renderRoutes(routes, { initialEntries: ["/cards/BP01-002"] })
  const card = await screen.findByRole("article")
  await within(card).findByRole("heading", { name: "BP01-002" })
  await waitFor(() => {
    expect(card).toHaveAttribute("aria-busy", "false")
    // The first card's slug replacement can otherwise overwrite the next navigation.
    expect(router.state.location.pathname).toContain("/cards/BP01-002/")
  })

  online = false
  await act(() => router.navigate("/cards/BP01EN-002?ed=en"))
  expect(await screen.findByText("資料載入失敗")).toBeVisible()
  expect(screen.queryByRole("heading", { name: "BP01-002" })).toBeNull()
  expect(screen.queryByText("切換卡片中…")).toBeNull()
})
