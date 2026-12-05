import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { createScanModelStore } from "../../data/scan-models"
import { parseScanManifest } from "../../domain/scan/manifest"
import type { UiLanguage } from "../../i18n"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderInRouter } from "../../test-utils"
import { memoryCache } from "../../test-utils/cache"
import {
  fakeScanCdn,
  fullCache,
  removeScanGpu,
  RUNTIME,
  SCAN_BASE,
  scanPublication,
  stubScanGpu,
} from "../../test-utils/scan-publication"
import { ScanModelsPage } from "./ScanModelsPage"

function setup(
  options: {
    cdn?: ReturnType<typeof fakeScanCdn>
    storage?: CacheStorage
    language?: UiLanguage
  } = {},
) {
  const cdn = options.cdn ?? fakeScanCdn()
  const storage = options.storage ?? memoryCache()
  const store = createScanModelStore({
    caches: () => storage,
    fetcher: cdn.fetcher,
    scanBase: () => SCAN_BASE,
    runtime: RUNTIME,
  })
  return {
    cdn,
    store,
    render: () =>
      renderInRouter(<ScanModelsPage store={store} />, {
        initialEntries: ["/cards/scan/models"],
        ...(options.language ? { language: options.language } : {}),
      }),
  }
}

const row = (name: string) => screen.findByRole("listitem", { name })
beforeEach(() => {
  stubScanGpu()
})
afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
  removeScanGpu()
  vi.restoreAllMocks()
})

describe("ScanModelsPage", () => {
  it("keeps the page frame while the first WebGPU check runs", async () => {
    stubScanGpu(() => new Promise(() => undefined))
    await setup().render()
    expect(screen.getByRole("status")).toHaveTextContent("正在檢查 WebGPU 支援…")
    expect(screen.getByRole("heading", { name: "拍卡辨識模型" })).toBeInTheDocument()
    expect(screen.getByRole("link", { name: "回查卡" })).toHaveAttribute("href", "/cards/scan")
  })

  it("checks WebGPU once per page load and shows the page at once when it opens again", async () => {
    const requestAdapter = vi.fn(() => Promise.resolve({}))
    stubScanGpu(requestAdapter)
    const { unmount } = await setup().render()
    expect(await row("找卡模型")).toBeInTheDocument()
    unmount()
    await setup().render()
    expect(screen.queryByText("正在檢查 WebGPU 支援…")).not.toBeInTheDocument()
    expect(screen.getByRole("button", { name: "下載所選模型" })).toBeInTheDocument()
    expect(requestAdapter).toHaveBeenCalledTimes(1)
  })

  it("offers card search and makes no model requests when the adapter request rejects", async () => {
    stubScanGpu(() => Promise.reject(new Error("blocked by driver")))
    const page = setup({ language: "ja" })
    await page.render()
    expect(
      await screen.findByText(
        /お使いの端末は WebGPU に対応していないため、カード読み取りを利用できません/,
      ),
    ).toBeInTheDocument()
    expect(screen.getByRole("link", { name: "カードを検索" })).toHaveAttribute("href", "/cards")
    expect(screen.queryByRole("button", { name: /ダウンロード/ })).not.toBeInTheDocument()
    expect(page.cdn.requests).toEqual([])
  })

  it("downloads the default small model and only fetches the large files after switching", async () => {
    const user = userEvent.setup()
    const publication = scanPublication({ small: 1 })
    const page = setup({ cdn: fakeScanCdn(publication) })
    await page.render()
    const rec = within(await row("辨識模型"))
    const small = await rec.findByRole("radio", { name: /小模型（預設）.*rec-s1/s })
    const large = rec.getByRole("radio", { name: /大模型.*rec-1/s })
    expect(small).toBeChecked()
    expect(large).not.toBeChecked()
    expect(rec.getByText("日版卡片索引")).toBeInTheDocument()

    const scanFiles = () =>
      page.cdn.requests
        .filter((url) => url.startsWith(`${SCAN_BASE}/`) && !url.endsWith("/manifest.json"))
        .map((url) => url.slice(SCAN_BASE.length + 1))
    const manifest = publication.manifest
    const smallGroup = manifest.small
    if (!smallGroup) throw new Error("fixture is missing the small publication")
    await user.click(screen.getByRole("button", { name: "下載所選模型" }))
    expect(await screen.findByText("所選模型已備妥")).toBeInTheDocument()
    expect(within(small).getByText("已下載")).toBeInTheDocument()
    expect(scanFiles()).toEqual(expect.arrayContaining([manifest.det.file, smallGroup.rec.file]))
    expect(scanFiles()).toContain(smallGroup.index.jp.vectors.file)
    expect(scanFiles()).not.toContain(manifest.rec.file)
    expect(scanFiles()).not.toContain(manifest.index.jp.vectors.file)
    expect(scanFiles()).not.toContain(smallGroup.index.en?.cards.file)
    expect(page.cdn.requests.filter((url) => url.endsWith(".wasm"))).toEqual([RUNTIME.urls[0]])

    await user.click(large)
    await within(large).findByText("已下載")
    expect(large).toBeChecked()
    expect(within(small).getByText("已下載")).toBeInTheDocument()
    expect(rec.getByText("模型 rec-1")).toBeInTheDocument()
    expect(scanFiles()).toContain(manifest.rec.file)
    expect(scanFiles()).toContain(manifest.index.jp.vectors.file)
  })

  it("keeps the old large cache available for deletion while defaulting to the small model", async () => {
    const user = userEvent.setup()
    const storage = memoryCache()
    const previous = scanPublication()
    const { rec, index } = parseScanManifest(previous.manifest)
    // Records and file keys written by the previous site's local cache.
    const cache = await storage.open("sve-scan-models-v1")
    await cache.put("/scan-models/installed/rec.json", Response.json({ rec, index }))
    for (const [file, bytes] of previous.files) {
      if (file === previous.manifest.det.file) continue
      await cache.put(
        `/scan-models/${file}`,
        new Response(bytes as Uint8Array<ArrayBuffer>, {
          headers: { "x-scan-bytes": String(bytes.byteLength) },
        }),
      )
    }

    const page = setup({ storage, cdn: fakeScanCdn(scanPublication({ small: 1 })) })
    await page.render()
    const recognizer = within(await row("辨識模型"))
    const small = await recognizer.findByRole("radio", { name: /小模型（預設）/ })
    const large = recognizer.getByRole("radio", { name: /大模型/ })
    expect(small).toBeChecked()
    expect(within(small).getByText("未下載")).toBeInTheDocument()
    expect(within(large).getByText("已下載")).toBeInTheDocument()
    await user.click(recognizer.getByRole("button", { name: "刪除大模型" }))
    await within(large).findByText("未下載")
    expect(small).toBeChecked()
    expect(page.cdn.requests.filter((url) => url.endsWith(".onnx"))).toEqual([])
  })

  it("offers only the large recogniser for an old publication", async () => {
    const page = setup()
    await page.render()
    const rec = within(await row("辨識模型"))
    const large = await rec.findByRole("radio", { name: /大模型.*rec-1/s })
    expect(large).toBeChecked()
    expect(rec.getAllByRole("radio")).toEqual([large])
    expect(rec.getByText("模型 rec-1")).toBeInTheDocument()
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  })

  it("deletes one part and lets it be downloaded again", async () => {
    const user = userEvent.setup()
    const page = setup()
    await page.store.download("det", "jp", () => undefined)
    await page.render()
    const det = await row("找卡模型")
    await user.click(await within(det).findByRole("button", { name: "刪除" }))
    expect(await within(det).findByRole("button", { name: "下載" })).toBeInTheDocument()
    expect(within(det).getByText("未下載")).toBeInTheDocument()
  })

  it("discards a download whose hash does not match and says so", async () => {
    const user = userEvent.setup()
    const cdn = fakeScanCdn()
    cdn.corrupt(scanPublication().manifest.det.file)
    await setup({ cdn }).render()
    const det = await row("找卡模型")
    await user.click(await within(det).findByRole("button", { name: "下載" }))
    expect(await within(det).findByRole("alert")).toHaveTextContent("驗證不符")
    expect(within(det).getByText("未下載")).toBeInTheDocument()
  })

  it("says when the device is out of space", async () => {
    const user = userEvent.setup()
    await setup({ storage: fullCache() }).render()
    const runtime = await row("WebGPU 執行引擎")
    await user.click(await within(runtime).findByRole("button", { name: "下載" }))
    expect(await within(runtime).findByRole("alert")).toHaveTextContent("裝置空間不足")
  })

  it("offers an update when a newer model is published", async () => {
    const page = setup()
    await page.store.download("rec", "jp", () => undefined)
    page.cdn.publish(scanPublication({ rec: 2 }))
    await page.render()
    const rec = await row("辨識模型")
    expect(await within(rec).findByRole("button", { name: "更新" })).toBeEnabled()
    expect(within(rec).getByText("模型 rec-2")).toBeInTheDocument()
  })

  it("asks for a site update instead of downloading a list it cannot read", async () => {
    await setup({ cdn: fakeScanCdn(scanPublication({ format: 2 })) }).render()
    expect(await screen.findByRole("alert")).toHaveTextContent("新格式")
    const det = await row("找卡模型")
    await waitFor(() => {
      expect(within(det).getByRole("button", { name: "下載" })).toBeDisabled()
    })
    expect(screen.getByRole("button", { name: "下載所選模型" })).toBeDisabled()
  })

  it("does not claim everything is downloaded while an edition's index is unpublished", async () => {
    prefsStore.set({ cardEdition: "en" })
    const page = setup({ cdn: fakeScanCdn(scanPublication({ en: null })) })
    await page.store.download("runtime-webgpu", "en", () => undefined)
    await page.store.download("det", "en", () => undefined)
    await page.render()
    expect(await screen.findByText("部分模型目前無法下載")).toBeInTheDocument()
    expect(within(await row("辨識模型")).getByText("英版卡片索引還沒有發佈。")).toBeInTheDocument()
  })

  it.each([
    ["ja", "カード認識モデル", "認識モデル"],
    ["en", "Card scan models", "Recogniser"],
  ] as const)("renders in %s", async (language, title, rec) => {
    await setup({ language }).render()
    expect(await row(rec)).toBeInTheDocument()
    expect(screen.getByRole("heading", { name: title })).toBeInTheDocument()
  })
})
