import { screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, describe, expect, it, vi } from "vitest"

import type { SITE_BUILD } from "../../app/site-build"
import type { SnapshotStatus } from "../../data"
import type { UiLanguage } from "../../i18n"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderInRouter } from "../../test-utils"
import { AboutSettings } from "./AboutSettings"

const COMMIT = "f8b70b0c4e2a91d35b7f6082ce14a9d3b5e7f201"
const mocked = vi.hoisted((): { site: typeof SITE_BUILD; status: SnapshotStatus } => ({
  site: { deploy: "dev", version: "", commit: "" },
  status: { state: "idle" },
}))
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

function show(
  status: SnapshotStatus,
  site: Partial<typeof mocked.site> = {},
  language: UiLanguage = "zh-TW",
) {
  Object.assign(mocked.site, { deploy: "dev", version: "", commit: COMMIT }, site)
  mocked.status = status
  prefsStore.set({ uiLanguage: language })
  return renderInRouter(<AboutSettings />, { language })
}

const about = (name = "關於") => screen.getByRole("region", { name })

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
})

describe("AboutSettings", () => {
  it("names the dev site by its commit and marks a preview snapshot", async () => {
    // The date follows data_version (as the footer does), not published_at.
    await show({ ...PREVIEW, publishedAt: "2026-11-30T23:30:00Z" })
    expect(about()).toHaveTextContent("開發版 · f8b70b0")
    expect(about()).toHaveTextContent("preview2026-11-29format 4.2.0")
    expect(about()).toHaveTextContent(/日文版 ver\. [\d.]+ · 英文版 ver\. [\d.]+/)
    expect(about()).toHaveTextContent("規則頁目前顯示日文版")
  })

  it("names a build nobody deployed as a local build", async () => {
    await show(PREVIEW, { deploy: "local" })
    expect(about()).toHaveTextContent("本機開發 · f8b70b0")
  })

  it("shows a prod release's version and a published snapshot's date only", async () => {
    await show(
      { ...PREVIEW, dataVersion: "20261129T050147Z-0001" },
      { deploy: "prod", version: "26.11.29" },
    )
    expect(about()).toHaveTextContent("26.11.29 · f8b70b0")
    expect(about()).toHaveTextContent("卡表資料2026-11-29format 4.2.0")
  })

  it.each<[SnapshotStatus, string]>([
    [{ state: "idle" }, "尚未載入"],
    [{ state: "loading", phase: "bootstrap" }, "載入中…"],
    [{ state: "error", kind: "network", detail: "offline" }, "卡表載入失敗"],
    [
      { ...PREVIEW, outdated: true, updateError: { kind: "network", detail: "offline" } },
      "無法更新卡表，目前仍使用此版本",
    ],
    [{ ...PREVIEW, unconfirmed: true }, "尚未向伺服器確認此版本是否最新"],
    [{ ...PREVIEW, entrySource: "previous" }, "已有較新的卡表，目前仍使用此版本"],
    [{ state: "ready", dataVersion: "x" }, "尚未載入"],
  ])("reports the snapshot state %#", async (status, text) => {
    await show(status)
    expect(about()).toHaveTextContent(text)
  })

  it("shows that cached data is unconfirmed after a failed update check", async () => {
    await show({
      ...PREVIEW,
      entrySource: "previous",
      outdated: true,
      unconfirmed: true,
      updateError: { kind: "network", detail: "offline" },
    })
    expect(about()).toHaveTextContent("preview2026-11-29format 4.2.0")
    expect(about()).toHaveTextContent("無法更新卡表，目前仍使用此版本")
    expect(about()).toHaveTextContent("尚未向伺服器確認此版本是否最新")
    expect(about()).not.toHaveTextContent("已有較新的卡表")
  })

  it("shows the active version while it updates", async () => {
    await show({ ...PREVIEW, updating: "manifest" })
    expect(about()).toHaveTextContent("preview2026-11-29format 4.2.0")
    expect(about()).toHaveTextContent("卡表更新中")
  })

  it.each([
    ["en", "About", "The rules page shows the English edition"],
    ["ja", "このサイトについて", "ルールページは日本語版を表示中"],
  ] as const)("shows the rules page's edition in %s", async (language, title, rules) => {
    await show(PREVIEW, {}, language)
    expect(about(title)).toHaveTextContent("preview2026-11-29format 4.2.0")
    expect(about(title)).toHaveTextContent(rules)
  })

  it("scrolls to itself when the footer's link brings the visitor here", async () => {
    const scrollIntoView = vi.fn()
    Element.prototype.scrollIntoView = scrollIntoView
    Object.assign(mocked.site, { deploy: "dev", version: "", commit: COMMIT })
    mocked.status = PREVIEW
    await renderInRouter(<AboutSettings />, { initialEntries: ["/settings#settings-about"] })
    expect(scrollIntoView).toHaveBeenCalledWith({ block: "start" })
  })

  it("holds the copy button until the snapshot has loaded", async () => {
    await show({ state: "loading", phase: "index" })
    expect(screen.getByRole("button", { name: "複製版本資訊" })).toBeDisabled()
    expect(about()).toHaveTextContent("卡表載入完成後即可複製")
  })

  it("copies the full version info with fixed English keys", async () => {
    const user = userEvent.setup()
    await show(PREVIEW)
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    const text = await navigator.clipboard.readText()
    expect(text.split("\n")).toHaveLength(6)
    expect(text.split("\n").slice(0, 5)).toEqual([
      "site: dev",
      `commit: ${COMMIT}`,
      "data_version: preview-20261129T050147Z-0001",
      "manifest: sha256:f94b",
      "format_version: 4.2.0",
    ])
    expect(text).toMatch(/\nrules: jp [\d.]+ \/ en [\d.]+$/)
    expect(await screen.findByText("已複製版本資訊")).toBeInTheDocument()
  })

  it("copies the snapshot state when nothing is loaded and reports a failed copy", async () => {
    const user = userEvent.setup()
    await show(
      { state: "error", kind: "network", detail: "offline" },
      { deploy: "prod", version: "26.11.29" },
    )
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    expect(await navigator.clipboard.readText()).toContain(
      "site: 26.11.29\n" + `commit: ${COMMIT}\ndata_version: (card data failed to load)`,
    )
    vi.spyOn(navigator.clipboard, "writeText").mockImplementationOnce(() => {
      throw new TypeError("clipboard unavailable")
    })
    await user.click(screen.getByRole("button", { name: "複製版本資訊" }))
    expect(await screen.findByText("無法複製版本資訊")).toBeInTheDocument()
  })
})
