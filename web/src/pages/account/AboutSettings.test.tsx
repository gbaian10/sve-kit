import { screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, describe, expect, it, vi } from "vitest"

import type { SnapshotStatus } from "../../data"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderInRouter } from "../../test-utils"
import { AboutSettings } from "./AboutSettings"

const COMMIT = "f8b70b0c4e2a91d35b7f6082ce14a9d3b5e7f201"
const mocked = vi.hoisted(() => {
  const status: SnapshotStatus = { state: "idle" }
  return { site: { deploy: "dev", version: "", commit: "" }, status }
})
vi.mock("../../app/site-build", () => ({ SITE_BUILD: mocked.site }))
vi.mock("../../app/snapshot", () => ({
  useActiveSnapshot: () => ({ status: mocked.status }),
}))

const PREVIEW: SnapshotStatus = {
  state: "ready",
  dataVersion: "preview-20261129T050147Z-0001",
  manifestHash: "sha256:f94b",
  publishedAt: "2026-11-29T05:01:47Z",
  formatVersion: "4.2.0",
}

function show(status: SnapshotStatus, site: Partial<typeof mocked.site> = {}) {
  Object.assign(mocked.site, { deploy: "dev", version: "", commit: COMMIT }, site)
  mocked.status = status
  return renderInRouter(<AboutSettings />)
}

const row = (label: string) => screen.getByText(label).closest("div")?.parentElement

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
})

describe("AboutSettings", () => {
  it("names the dev site by its commit and marks a preview snapshot", async () => {
    prefsStore.set({ uiLanguage: "zh-TW" })
    await show(PREVIEW)
    expect(screen.getByRole("heading", { name: "關於" })).toBeInTheDocument()
    expect(row("網站版本")).toHaveTextContent("開發版 · f8b70b0")
    expect(row("卡表資料")).toHaveTextContent("preview 2026-11-29 · schema 4.2.0")
    expect(row("綜合規則")).toHaveTextContent(/^綜合規則日文版 ver\. [\d.]+ · 英文版 ver\. [\d.]+/)
    expect(row("綜合規則")).toHaveTextContent("規則頁目前顯示日文版")
  })

  it("shows a prod release's version and a published snapshot's date only", async () => {
    await show(
      { ...PREVIEW, dataVersion: "20261129T050147Z-0001" },
      { deploy: "prod", version: "26.11.29" },
    )
    expect(row("網站版本")).toHaveTextContent("26.11.29 · f8b70b0")
    expect(row("卡表資料")).toHaveTextContent(/^卡表資料2026-11-29 · schema 4\.2\.0$/)
  })

  it.each<[SnapshotStatus, string]>([
    [{ state: "idle" }, "尚未載入"],
    [{ state: "loading", phase: "bootstrap" }, "載入中…"],
    [{ state: "error", kind: "network", detail: "offline" }, "卡表載入失敗"],
    [{ ...PREVIEW, outdated: true }, "已有較新的卡表，重新整理後套用"],
    [{ ...PREVIEW, unconfirmed: true }, "尚未向伺服器確認是否最新"],
    [{ state: "ready", dataVersion: "x" }, "尚未載入"],
  ])("reports the snapshot state %#", async (status, text) => {
    await show(status)
    expect(row("卡表資料")).toHaveTextContent(text)
  })

  it("follows the rules page's edition for the interface language", async () => {
    prefsStore.set({ uiLanguage: "en" })
    await show(PREVIEW)
    expect(row("綜合規則")).toHaveTextContent("規則頁目前顯示英文版")
  })

  it("copies the full version info with fixed English keys", async () => {
    const user = userEvent.setup()
    await show(PREVIEW)
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    const text = await navigator.clipboard.readText()
    expect(text.split("\n").slice(0, 6)).toEqual([
      "site: dev",
      `commit: ${COMMIT}`,
      "deploy: dev",
      "data_version: preview-20261129T050147Z-0001",
      "format_version: 4.2.0",
      "manifest: sha256:f94b",
    ])
    expect(text).toMatch(/\nrules: jp [\d.]+ \/ en [\d.]+$/)
    expect(await screen.findByText("已複製版本資訊")).toBeInTheDocument()
  })

  it("copies the snapshot state when nothing is loaded and reports a failed copy", async () => {
    const user = userEvent.setup()
    await show({ state: "loading", phase: "index" }, { deploy: "prod", version: "26.11.29" })
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    expect(await navigator.clipboard.readText()).toContain(
      "site: 26.11.29\n" + `commit: ${COMMIT}\ndeploy: prod\ndata_version: (loading)`,
    )
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValueOnce(new Error("denied"))
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    expect(await screen.findByText("無法複製，請手動選取")).toBeInTheDocument()
  })
})
