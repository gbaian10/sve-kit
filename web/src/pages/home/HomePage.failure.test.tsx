import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterAll, beforeEach, expect, it, vi } from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { routes } from "../../app/routes"
import { type JsonObject, objectValue, stringValue } from "../../data"
import { prefsStore, recentStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { serveFiles } from "../../test-utils/fixture-fetch"
import { TestSearchWorker } from "../../test-utils/search-worker"

const built = await buildSnapshot({ encodeImage: () => Promise.resolve(new Uint8Array([1])) })

beforeEach(() => vi.stubGlobal("Worker", TestSearchWorker))

afterAll(() => {
  vi.unstubAllGlobals()
})

it("keeps the home page and the typed text when the catalog fails to load", async () => {
  // The index points at a manifest whose bytes do not match its hash.
  const files = new Map(built.files)
  const index = objectValue(
    JSON.parse(new TextDecoder().decode(files.get("snapshots/versions/index.json"))) as JsonObject,
  )
  const path = "snapshots/manifests/broken.json"
  objectValue(index["current"])["manifest_path"] = path
  objectValue(index["current"])["manifest_sha256"] = `sha256:${"0".repeat(64)}`
  files.set(path, new TextEncoder().encode("{}"))
  files.set("snapshots/versions/index.json", new TextEncoder().encode(JSON.stringify(index)))
  serveFiles(files)
  prefsStore.set({ uiLanguage: "zh-TW" })
  const { router } = await renderRoutes(routes, { initialEntries: ["/"] })
  const alert = await screen.findByRole("alert")
  expect(within(alert).getByRole("button", { name: "重試" })).toBeVisible()
  const user = userEvent.setup()
  const input = screen.getByRole("combobox")
  await user.type(input, "bp01{Enter}")
  expect(input).toHaveValue("bp01")
  expect(router.state.location.pathname).toBe("/")
  expect(screen.getByText("卡片資料載入失敗，暫時無法搜尋。")).toBeVisible()
  expect(screen.queryByRole("listbox")).toBeNull()
  expect(screen.getByRole("button", { name: "隨機一張" })).toBeDisabled()
  expect(screen.getByRole("region", { name: "官方最新消息" })).toBeVisible()
})

it("keeps the typed text and stored recent ids while preparing card data, then searches once", async () => {
  const startup = (built.manifest["files"] as JsonObject[]).filter(
    (file) => file["purpose"] === "catalog" && (file["region"] === "jp" || file["region"] === null),
  )
  const held = stringValue(startup[0]?.["path"])
  // The case above published another index at the same revision; a newer revision is a
  // legitimate new version rather than a changed old one.
  const index = objectValue(
    JSON.parse(
      new TextDecoder().decode(built.files.get("snapshots/versions/index.json")),
    ) as JsonObject,
  )
  index["revision"] = Number(index["revision"]) + 1
  const files = new Map(built.files)
  files.set("snapshots/versions/index.json", new TextEncoder().encode(JSON.stringify(index)))
  let release = () => {}
  const gate = new Promise<void>((resolve) => {
    release = resolve
  })
  vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const key = url.replace(/^.*\/cdn\//u, "")
    if (key === held) await gate
    const body = files.get(key)
    return body ? new Response(body.slice().buffer) : new Response(null, { status: 404 })
  })
  recentStore.push("p:unknown")
  recentStore.push("p:bp01-001")
  prefsStore.set({ uiLanguage: "zh-TW" })
  const { router } = await renderRoutes(routes, { initialEntries: ["/"] })
  const user = userEvent.setup()

  // The shell and the search are usable before any data arrives.
  await screen.findByRole("progressbar", { name: "卡片資料準備進度" })
  const random = screen.getByRole("button", { name: "隨機一張" })
  expect(random).toBeDisabled()
  const recent = within(screen.getByRole("region", { name: "最近查看" }))
  expect(recent.getByRole("list", { name: "最近查看載入中" })).toHaveAttribute("aria-busy", "true")
  expect(recent.getAllByRole("listitem")).toHaveLength(2)

  const input = screen.getByRole("combobox")
  await user.type(input, "bp01-51{Enter}")
  expect(input).toHaveValue("bp01-51")
  expect(router.state.location.pathname).toBe("/")
  expect(screen.getByText("可以先輸入，卡片資料準備好後會自動搜尋。")).toBeVisible()
  expect(screen.queryByRole("listbox")).toBeNull()
  expect(screen.queryByRole("button", { name: /看全部/u })).toBeNull()
  expect(screen.queryByText("沒有符合的卡")).toBeNull()

  release()
  // Once the catalog is complete the last input is searched without another keystroke.
  const list = await screen.findByRole("listbox", { name: "建議" }, { timeout: 4000 })
  expect(within(list).getAllByRole("option")[0]).toHaveTextContent("BP01-051")
  expect(screen.getByRole("button", { name: /看全部/u })).toBeVisible()
  await waitFor(() => {
    expect(random).toBeEnabled()
    expect(recent.getAllByRole("link")).toHaveLength(1)
  })
  expect(recentStore.get()).toEqual(["p:bp01-001", "p:unknown"])
})
