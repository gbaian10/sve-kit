import { act, renderHook, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import type { ReactNode } from "react"
import { I18nextProvider } from "react-i18next"
import { MemoryRouter } from "react-router"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { toggleClass } from "../../domain/scan/class-pick"
import type { ScanCard } from "../../domain/scan/search"
import { TestAppWorker } from "../../test-utils/app-workers"
import { memoryCache } from "../../test-utils/cache"
import { stubCanvas2d } from "../../test-utils/canvas-2d"
import { serveFiles } from "../../test-utils/fixture-fetch"
import {
  fakeScanCdn,
  removeScanGpu,
  RUNTIME,
  SCAN_BASE,
  scanPublication,
  stubScanGpu,
} from "../../test-utils/scan-publication"

const SCAN_PARTS = ["runtime-webgpu", "det", "rec"] as const

// ONNX Runtime does not run in jsdom: a stand-in answers with the real models' output names. With
// `sees.card`, the finder sees one card in the middle and the recogniser reads it as BP01-001.
const sees = vi.hoisted(() => ({ card: false, rejectStart: false }))
vi.mock("onnxruntime-web/webgpu", () => {
  class Tensor {
    readonly data: Float32Array
    readonly dims: readonly number[]
    constructor(_type: string, data: Float32Array, dims: readonly number[]) {
      this.data = data
      this.dims = dims
    }
  }
  const session = (model: string) => ({
    inputMetadata: [{ name: "image", isTensor: true, shape: [1, 3, 256, 256] }],
    outputNames: model.startsWith("det") ? ["heat", "corners"] : ["embedding"],
    run: (feeds: { image: Tensor }) => {
      if (model.startsWith("det")) {
        const heat = new Float32Array(1024)
        const corners = new Float32Array(8192)
        if (sees.card) {
          const at = 16 * 32 + 16
          heat[at] = 0.9
          ;[-3, -4.2, 3, -4.2, 3, 4.2, -3, 4.2].forEach((offset, channel) => {
            corners[channel * 1024 + at] = offset
          })
        }
        return Promise.resolve({ heat: { data: heat }, corners: { data: corners } })
      }
      const count = feeds.image.dims[0] ?? 0
      const data = new Float32Array(count * 4)
      if (sees.card) for (let at = 0; at < count; at += 1) data[at * 4] = 1
      return Promise.resolve({ embedding: { data } })
    },
    release: () => Promise.resolve(),
  })
  return {
    env: { wasm: {} },
    Tensor,
    InferenceSession: {
      create: (bytes: Uint8Array) =>
        sees.rejectStart
          ? Promise.reject(new Error("no adapter"))
          : Promise.resolve(session(new TextDecoder().decode(bytes))),
    },
  }
})

/** A back camera whose permission prompt answers when the test says so. */
function stubCamera() {
  const stopped: string[] = []
  let asked = 0
  let grant: () => void = () => undefined
  let focused: () => void = () => undefined
  let holdFocus = false
  const track = {
    stop: () => {
      stopped.push("video")
    },
    // An optical zoom up to 2×; the presets beyond it scale the picture.
    getCapabilities: () => ({ zoom: { min: 1, max: 2 } }),
    applyConstraints: () =>
      holdFocus
        ? new Promise<void>((resolve) => {
            focused = resolve
          })
        : Promise.resolve(),
  }
  const stream = { getTracks: () => [track], getVideoTracks: () => [track] }
  // jsdom has no camera API; give this navigator one for the test.
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      getUserMedia: () =>
        new Promise((resolve) => {
          asked += 1
          grant = () => {
            resolve(stream)
          }
        }),
    },
  })
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue()
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockReturnValue()
  return {
    stopped,
    asked: () => asked,
    grant: () => {
      grant()
    },
    holdFocus: () => {
      holdFocus = true
    },
    focus: () => {
      focused()
    },
  }
}

// The page names classes and recognised cards from the snapshot, through the search worker.
const built = await buildSnapshot({
  encodeImage: () => Promise.resolve(new TextEncoder().encode("stub")),
})
// The page keeps a few things for as long as its tab stays open: that the camera was on, the class
// pick, the open engine, the snapshot client. Every case is its own page load, so it loads the
// page's modules anew instead of inheriting them from the case before.
async function loadPage() {
  vi.resetModules()
  const [page, engine, hooks, settings, utils, models, i18n] = await Promise.all([
    import("./ScanPage"),
    import("./engine"),
    import("./scan-hooks"),
    import("../../settings"),
    import("../../test-utils"),
    import("../../data/scan-models"),
    import("../../i18n"),
  ])
  return {
    ScanPage: page.ScanPage,
    closeScanEngine: engine.closeScanEngine,
    useScanResults: hooks.useScanResults,
    DEFAULT_PREFS: settings.DEFAULT_PREFS,
    prefsStore: settings.prefsStore,
    saveAimScale: settings.saveAimScale,
    savedAimScale: settings.savedAimScale,
    renderInRouter: utils.renderInRouter,
    createScanModelStore: models.createScanModelStore,
    createI18n: i18n.createI18n,
  }
}
let app: Awaited<ReturnType<typeof loadPage>>
// A page load ends with its workers; one left running would answer for a later case.
const workers: ReturnType<typeof TestAppWorker>[] = []
function PageWorker(url: URL | string) {
  const worker = TestAppWorker(url)
  workers.push(worker)
  return worker
}

beforeEach(async () => {
  app = await loadPage()
  stubScanGpu()
  serveFiles(built.files)
  vi.stubGlobal("Worker", PageWorker)
})
// What the browser itself keeps between page loads is put back as well.
afterEach(() => {
  removeScanGpu()
  Reflect.deleteProperty(navigator, "mediaDevices")
  sees.card = false
  sees.rejectStart = false
  app.closeScanEngine()
  for (const worker of workers.splice(0)) worker.terminate()
  app.prefsStore.set(app.DEFAULT_PREFS)
  app.saveAimScale(1)
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

const container = () => document.body

function setup() {
  const storage = memoryCache()
  const cdn = fakeScanCdn()
  const store = app.createScanModelStore({
    caches: () => storage,
    fetcher: cdn.fetcher,
    scanBase: () => SCAN_BASE,
    runtime: RUNTIME,
  })
  return {
    cdn,
    store,
    render: () =>
      app.renderInRouter(<app.ScanPage store={store} />, { initialEntries: ["/cards/scan"] }),
  }
}

describe("ScanPage", () => {
  it("offers card search and makes no model requests when the WebGPU API is absent", async () => {
    removeScanGpu()
    const page = setup()
    await page.render()
    expect(await screen.findByText(/你的裝置不支援 WebGPU，無法使用拍卡辨識/)).toBeInTheDocument()
    expect(screen.getByRole("link", { name: "搜尋卡片" })).toHaveAttribute("href", "/cards")
    expect(screen.queryByRole("button", { name: /開啟相機/ })).not.toBeInTheDocument()
    expect(screen.queryByRole("button", { name: /下載模型/ })).not.toBeInTheDocument()
    expect(page.cdn.requests).toEqual([])
  })

  it("reports when the WebGPU engine cannot start", async () => {
    sees.rejectStart = true
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    const user = userEvent.setup()
    await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    expect(
      await screen.findByText(/WebGPU 無法啟動。請試用最新版 Chrome 或 Safari/),
    ).toBeInTheDocument()
  })

  it("asks to download the models first, downloads them in place, then offers the camera", async () => {
    const user = userEvent.setup()
    const page = setup()
    const publication = scanPublication({ small: 1 })
    const { manifest } = publication
    const small = manifest.small
    if (!small) throw new Error("fixture is missing the small publication")
    page.cdn.publish(publication)
    await page.render()
    expect(await screen.findByText(/第一次使用要先下載辨識模型/)).toBeInTheDocument()
    expect(screen.getByRole("link", { name: "管理模型" })).toHaveAttribute(
      "href",
      "/cards/scan/models",
    )
    expect(screen.queryByRole("button", { name: /開啟相機/ })).not.toBeInTheDocument()

    await user.click(screen.getByRole("button", { name: /下載模型/ }))
    expect(await screen.findByRole("button", { name: /開啟相機/ })).toBeEnabled()
    expect(screen.getByText("辨識結果會出現在這裡")).toBeInTheDocument()
    expect(page.cdn.requests).toContain(`${SCAN_BASE}/${small.rec.file}`)
    expect(page.cdn.requests).not.toContain(`${SCAN_BASE}/${manifest.rec.file}`)
  })

  it("starts with the camera offer when the models are already on the device", async () => {
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.render()
    expect(await screen.findByRole("button", { name: /開啟相機/ })).toBeInTheDocument()
    expect(screen.getByRole("link", { name: "模型" })).toHaveAttribute("href", "/cards/scan/models")
  })

  it("runs the camera, and locks and resumes the result from the keyboard", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    const lock = await screen.findByRole("button", { name: "鎖定結果" })
    expect(lock).toHaveAttribute("aria-pressed", "false")
    lock.focus()
    await user.keyboard("{Enter}")
    expect(lock).toHaveAttribute("aria-pressed", "true")
    expect(screen.getByRole("status")).toHaveTextContent("已鎖定，點畫面繼續")
    await user.keyboard(" ")
    expect(lock).toHaveAttribute("aria-pressed", "false")
  })

  it("keeps the camera on when the account menu switches the card edition", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.store.download("rec", "en", () => undefined)
    await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    await screen.findByRole("button", { name: "鎖定結果" })
    act(() => {
      app.prefsStore.set({ cardEdition: "en" })
    })
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)))
    expect(screen.getByRole("button", { name: "鎖定結果" })).toBeInTheDocument()
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    expect(camera.stopped).toEqual([])
  })

  it("turns the camera back on by itself when the page is opened again", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    const { unmount } = await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    await screen.findByRole("button", { name: "鎖定結果" })
    unmount()
    await page.render()
    // No click this time: the page asks for the camera itself once it knows the models are there.
    await waitFor(() => {
      expect(camera.asked()).toBe(2)
    })
    camera.grant()
    expect(await screen.findByRole("button", { name: "鎖定結果" })).toBeInTheDocument()
  })

  it("closes a camera whose permission arrives after the page was left", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    const { unmount } = await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    // Give the engine time to load, so the page is waiting on the permission prompt.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)))
    unmount()
    camera.grant()
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)))
    expect(camera.stopped).toEqual(["video"])
  })

  it("recognises the card in view, and follows zoom, orientation, class and lock changes", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    stubCanvas2d()
    sees.card = true
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640)
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(480)
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(
      DOMRect.fromRect({ x: 0, y: 0, width: 390, height: 520 }),
    )
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    expect(await screen.findByText("認出來了", {}, { timeout: 10_000 })).toBeInTheDocument()
    expect(
      await screen.findByRole("link", { name: /BP01-001/ }, { timeout: 10_000 }),
    ).toHaveAttribute("href", "/cards/BP01-001")
    await user.click(screen.getByRole("button", { name: "2×" }))
    expect(screen.getByRole("button", { name: "2×" })).toHaveAttribute("aria-pressed", "true")
    await user.click(screen.getByRole("button", { name: "3×" }))
    expect(container().querySelector("video")?.style.transform).toBe("scale(1.5)")
    // The frame shrinks from its corner handle and remembers the size.
    const handle = screen.getByRole("slider", { name: "上下拖曳調整框的大小" })
    expect(handle).toHaveAttribute("aria-valuenow", "100")
    handle.focus()
    await user.keyboard("{ArrowDown}{ArrowDown}")
    expect(handle).toHaveAttribute("aria-valuenow", "90")
    expect(app.savedAimScale()).toBe(0.9)
    await user.click(screen.getByRole("button", { name: "直放" }))
    expect(screen.getByRole("button", { name: "橫放" })).toHaveAttribute("aria-pressed", "true")
    const classes = await screen.findByRole("group", { name: "職業" }, { timeout: 15_000 })
    const [first] = within(classes).getAllByRole("button")
    if (!first) throw new Error("class buttons")
    await user.click(first)
    expect(first).toHaveAttribute("aria-pressed", "true")
    // Tapping the picture locks too.
    await user.click(container().querySelector("video") as HTMLVideoElement)
    expect(screen.getByRole("button", { name: "鎖定結果" })).toHaveAttribute("aria-pressed", "true")
  }, 40_000)

  it("ignores a late answer for an edition the user already switched away from", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.store.download("rec", "en", () => undefined)
    let refuseEnglish: (cause: Error) => void = () => undefined
    const englishAsked = vi.fn()
    const japaneseAsked = vi.fn()
    const held = {
      ...page.store,
      load: (edition: "jp" | "en") => {
        if (edition === "jp") {
          japaneseAsked()
          return page.store.load(edition, "rec")
        }
        return new Promise<never>((_, reject) => {
          refuseEnglish = reject
          englishAsked()
        })
      },
    }
    await app.renderInRouter(<app.ScanPage store={held} />, { initialEntries: ["/cards/scan"] })
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    await screen.findByRole("button", { name: "鎖定結果" })
    act(() => {
      app.prefsStore.set({ cardEdition: "en" })
    })
    // The late answer is the English load's: it has to be on its way before the switch back,
    // and the page has to have moved on to the Japanese models before it arrives.
    await waitFor(() => {
      expect(englishAsked).toHaveBeenCalled()
    })
    japaneseAsked.mockClear()
    act(() => {
      app.prefsStore.set({ cardEdition: "jp" })
    })
    await waitFor(() => {
      expect(japaneseAsked).toHaveBeenCalled()
    })
    await act(async () => {
      refuseEnglish(new Error("late"))
      await new Promise((resolve) => setTimeout(resolve, 20))
    })
    expect(camera.stopped).toEqual([])
    expect(screen.getByRole("button", { name: "鎖定結果" })).toBeInTheDocument()
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  })

  it("does not come back on after an edition switch stopped a camera still starting", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    camera.holdFocus()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    await page.render()
    await user.click(await screen.findByRole("button", { name: /開啟相機/ }))
    camera.grant()
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)))
    // The English index is not on this device: the switch stops the camera and offers the download.
    act(() => {
      app.prefsStore.set({ cardEdition: "en" })
    })
    expect(await screen.findByRole("button", { name: /下載模型/ })).toBeInTheDocument()
    await act(async () => {
      camera.focus()
      await new Promise((resolve) => setTimeout(resolve, 20))
    })
    expect(screen.queryByRole("button", { name: "鎖定結果" })).not.toBeInTheDocument()
    expect(screen.getByRole("button", { name: /下載模型/ })).toBeInTheDocument()
    // Stopping a track twice is harmless; what matters is that it stopped.
    expect(camera.stopped).toContain("video")
  })

  it("keeps one camera start at a time and closes it when the page is left", async () => {
    const user = userEvent.setup()
    const camera = stubCamera()
    const page = setup()
    for (const part of SCAN_PARTS) await page.store.download(part, "jp", () => undefined)
    let release: () => void = () => undefined
    const gate = new Promise<void>((resolve) => {
      release = resolve
    })
    const slow = {
      ...page.store,
      load: (edition: "jp" | "en") => gate.then(() => page.store.load(edition, "rec")),
    }
    const { unmount } = await app.renderInRouter(<app.ScanPage store={slow} />, {
      initialEntries: ["/cards/scan"],
    })
    const open = await screen.findByRole("button", { name: /開啟相機|讀取模型/ })
    await user.click(open)
    expect(screen.getByRole("button", { name: /讀取模型|開啟相機/ })).toBeDisabled()
    await act(async () => {
      release()
      await new Promise((resolve) => setTimeout(resolve, 20))
    })
    camera.grant()
    await screen.findByRole("button", { name: "鎖定結果" })
    unmount()
    expect(camera.stopped).toEqual(["video"])
  })

  it("switches between portrait and sideways cards", async () => {
    const user = userEvent.setup()
    await setup().render()
    const turn = await screen.findByRole("button", { name: "直放" })
    expect(turn).toHaveAttribute("aria-pressed", "false")
    await user.click(turn)
    expect(screen.getByRole("button", { name: "橫放" })).toHaveAttribute("aria-pressed", "true")
  })
})

describe("class pick", () => {
  it("means every class when empty, brings neutral along with the first class, and lets neutral go", () => {
    expect(toggleClass([], "elf")).toEqual(["elf", "neutral"])
    expect(toggleClass(["elf", "neutral"], "neutral")).toEqual(["elf"])
    expect(toggleClass(["elf"], "dragon")).toEqual(["elf", "dragon"])
    expect(toggleClass(["elf"], "elf")).toEqual([])
    expect(toggleClass([], "neutral")).toEqual(["neutral"])
  })
})

describe("scan results", () => {
  it("names a front face from the site and shows another face with its own picture", async () => {
    const i18n = await app.createI18n("zh-TW")
    const wrapper = ({ children }: { readonly children: ReactNode }) => (
      <I18nextProvider i18n={i18n}>
        <MemoryRouter initialEntries={["/cards/scan"]}>{children}</MemoryRouter>
      </I18nextProvider>
    )
    const face = (f: number): ScanCard => ({
      no: "BP01-001",
      cardId: "c:bp01-001",
      imageId: 1001,
      face: f,
      name: f ? "back" : "front",
      artGroup: "",
      classCode: "",
    })
    const cards = [face(0), face(1)]
    const { result } = renderHook(() => app.useScanResults(cards, "jp"), { wrapper })
    await waitFor(
      () => {
        expect(result.current.results[0]?.summary?.cardNo).toBe("BP01-001")
      },
      { timeout: 25_000 },
    )
    expect(result.current.results[0]?.name).toBeDefined()
    expect(result.current.results[1]).toMatchObject({ summary: undefined, name: undefined })
    expect(result.current.results[1]?.faceImage).toMatch(/\/images\/card_s\/1001-f1\.webp$/u)
  }, 30_000)
})
