import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import { afterEach, expect, it, vi } from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { routes } from "../../app/routes"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { TestAppWorker } from "../../test-utils/app-workers"
import { TestSearchWorker } from "../../test-utils/search-worker"

const built = await buildSnapshot({ encodeImage: () => Promise.resolve(new Uint8Array([1])) })

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it("shows the name before the selected image and starts search after the complete card paints", async () => {
  const marks: string[] = []
  const mark = performance.mark.bind(performance)
  vi.spyOn(performance, "mark").mockImplementation((name, options) => {
    if (name.startsWith("sve-card-")) marks.push(name)
    return mark(name, options)
  })
  const image = Promise.withResolvers<undefined>()
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => image.promise,
  })
  vi.stubGlobal("Worker", TestAppWorker)
  const send = vi.spyOn(TestSearchWorker.prototype, "postMessage")
  vi.stubGlobal("fetch", (input: string | URL | Request) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const data = built.files.get(url.replace(/^.*\/cdn\//u, ""))
    return Promise.resolve(
      data ? new Response(data.slice().buffer) : new Response(null, { status: 404 }),
    )
  })
  prefsStore.set({ uiLanguage: "zh-TW", backgroundDownloads: true, preloadNeighbours: true })
  const { router } = await renderRoutes(routes, {
    initialEntries: ["/cards/BP01-002/wrong?ed=en&keep=1"],
  })
  await waitFor(() => {
    expect(marks).toContain("sve-card-name-visible")
  })
  expect(marks).not.toContain("sve-card-first-screen")
  expect(send.mock.calls.some(([message]) => message.kind === "load")).toBe(false)
  image.resolve(undefined)
  await waitFor(() => {
    expect(marks).toContain("sve-card-first-screen")
  })
  expect(marks.indexOf("sve-card-name-visible")).toBeLessThan(
    marks.indexOf("sve-card-first-screen"),
  )
  await waitFor(() => {
    expect(send.mock.calls.some(([message]) => message.kind === "load")).toBe(true)
    expect(router.state.location.pathname).not.toContain("wrong")
    expect(router.state.location.search).toBe("?ed=en&keep=1")
  })
  const card = screen.getByRole("article")
  expect(within(card).getByRole("heading", { name: "BP01-002" })).toBeVisible()

  const delayed = Promise.withResolvers<undefined>()
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => delayed.promise,
  })
  await act(() => router.navigate("/cards/BP01-001"))
  await within(card).findByRole("heading", { name: "BP01-001" })
  // React runs the canonical replace before any real input; a scripted navigation must not overtake it.
  await waitFor(() => {
    expect(router.state.location.pathname).toMatch(/^\/cards\/BP01-001\/./u)
  })
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => Promise.resolve(),
  })
  await act(() => router.navigate("/cards/BP01EN-002/wrong?ed=en"))
  await within(card).findByRole("heading", { name: "BP01EN-002" })
  await act(async () => {
    delayed.resolve(undefined)
    await delayed.promise
  })
  await waitFor(() => {
    expect(within(card).queryByRole("heading", { name: "BP01-001" })).toBeNull()
    expect(router.state.location.pathname).toContain("/cards/BP01EN-002/")
    expect(router.state.location.pathname).not.toContain("wrong")
  })
})

it("keeps the card readable when its image fails and retries the image after reconnecting", async () => {
  let decode = (): Promise<void> => Promise.reject(new Error("offline"))
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => decode(),
  })
  vi.stubGlobal("Worker", TestAppWorker)
  vi.stubGlobal("fetch", (input: string | URL | Request) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const data = built.files.get(url.replace(/^.*\/cdn\//u, ""))
    return Promise.resolve(
      data ? new Response(data.slice().buffer) : new Response(null, { status: 404 }),
    )
  })
  prefsStore.set({ uiLanguage: "zh-TW" })
  await renderRoutes(routes, { initialEntries: ["/cards/BP01-002"] })
  const card = await screen.findByRole("article")
  const image = await waitFor(() => {
    const found = card.querySelector("[data-selected-card-images] img")
    if (!found) throw new Error("missing selected image")
    return found
  })
  fireEvent.error(image)
  expect(await within(card).findByText("卡圖載入失敗")).toBeVisible()
  expect(within(card).getByRole("heading", { name: "BP01-002" })).toBeVisible()

  decode = () => Promise.resolve()
  act(() => {
    window.dispatchEvent(new Event("online"))
  })
  await waitFor(() => {
    expect(
      card
        .querySelector("[data-selected-card-images] [data-image-state]")
        ?.getAttribute("data-image-state"),
    ).toBe("shown")
  })
  expect(within(card).queryByText("卡圖載入失敗")).toBeNull()
})
