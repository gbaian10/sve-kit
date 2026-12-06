import type * as Ort from "onnxruntime-web/webgpu"
import { afterEach, describe, expect, it } from "vitest"

import { createScanModelStore } from "../../data/scan-models"
import { memoryCache } from "../../test-utils/cache"
import { fakeScanCdn, RUNTIME, SCAN_BASE, scanPublication } from "../../test-utils/scan-publication"
import { closeScanEngine, openScanEngine, scanEngineSources, ScanEngineStartError } from "./engine"

const SCAN_PARTS = ["runtime-webgpu", "det", "rec"] as const

interface Run {
  readonly model: string
  readonly dims: readonly number[]
  readonly data: Float32Array
}

/** Stands in for ONNX Runtime: records each run and answers like the real models' output names. */
function fakeOrt(
  runs: Run[],
  life = { created: 0, released: 0, failOn: "" },
  providers: string[][] = [],
  detBatch: number | string = 1,
) {
  class Tensor {
    readonly data: Float32Array
    readonly dims: readonly number[]
    constructor(_type: string, data: Float32Array, dims: readonly number[]) {
      this.data = data
      this.dims = dims
    }
  }
  const session = (model: string) => ({
    inputMetadata: [{ name: "image", isTensor: true, shape: [detBatch, 3, 256, 256] }],
    release: () => {
      life.released += 1
      return Promise.resolve()
    },
    outputNames: model.startsWith("det") ? ["heat", "corners"] : ["embedding"],
    run: (feeds: { image: Tensor }): Promise<Record<string, { data: Float32Array }>> => {
      const { data, dims } = feeds.image
      runs.push({ model, dims, data: data.slice() })
      if (model.startsWith("det")) {
        const cells = 32 * 32
        const count = dims[0] ?? 0
        const heat = new Float32Array(count * cells)
        const corners = new Float32Array(count * 8 * cells)
        for (let slot = 0; slot < count; slot += 1) {
          const peak = 33 + slot
          heat[slot * cells + peak] = 0.9
          corners[slot * 8 * cells + peak] = slot * 0.5
        }
        return Promise.resolve({
          heat: { data: heat },
          corners: { data: corners },
        })
      }
      // Each sample's embedding is its first and last red value, so order and turns are visible.
      const n = dims[0] ?? 0
      const plane = (dims[2] ?? 0) * (dims[3] ?? 0)
      const dim = model.startsWith("rec-small") ? 2 : 4
      const out = new Float32Array(n * dim)
      for (let i = 0; i < n; i += 1) {
        out[i * dim] = data[i * 3 * plane] ?? 0
        out[i * dim + 1] = data[i * 3 * plane + plane - 1] ?? 0
      }
      return Promise.resolve({ embedding: { data: out } })
    },
  })
  const ort = {
    env: { wasm: {} as Record<string, unknown> },
    Tensor,
    InferenceSession: {
      create: (bytes: Uint8Array, options?: { executionProviders: readonly string[] }) => {
        if (options) providers.push([...options.executionProviders])
        const model = new TextDecoder().decode(bytes)
        if (life.failOn && model.startsWith(life.failOn))
          return Promise.reject(new Error("bad model"))
        life.created += 1
        return Promise.resolve(session(model))
      },
    },
  }
  return ort
}

async function installedModels() {
  const cdn = fakeScanCdn()
  const storage = memoryCache()
  const store = createScanModelStore({
    caches: () => storage,
    fetcher: cdn.fetcher,
    scanBase: () => SCAN_BASE,
    runtime: RUNTIME,
  })
  for (const part of SCAN_PARTS) await store.download(part, "jp", () => undefined)
  return store.load("jp", "rec")
}

/** The shared engine for JP, built from the stored models with a stand-in runtime. */
async function engineWith(
  runs: Run[] = [],
  life = { created: 0, released: 0, failOn: "" },
  detBatch: number | string = 1,
) {
  const models = await installedModels()
  return openScanEngine("jp", "rec", undefined, {
    load: () => Promise.resolve(models),
    runtime: () => Promise.resolve(fakeOrt(runs, life, [], detBatch) as unknown as typeof Ort),
  })
}

afterEach(() => {
  closeScanEngine()
})

describe("scan engine", () => {
  it("hands the stored runtime to ONNX Runtime and reads the models' conventions from the manifest", async () => {
    const runs: Run[] = []
    const ort = fakeOrt(runs)
    const models = await installedModels()
    const engine = await openScanEngine("jp", "rec", undefined, {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(ort as unknown as typeof Ort),
    })
    expect((ort.env.wasm["wasmBinary"] as Uint8Array).length).toBe(RUNTIME.bytes)
    expect(ort.env.wasm["numThreads"]).toBe(1)
    expect(engine.cardSize).toEqual({ width: 224, height: 312 })
    expect(engine.det.grow).toBe(1)
    expect(engine.index.scoring.accept).toBe(0.5)
    expect(engine.index.cards).toHaveLength(5)
  })

  it("uses each recogniser's tensors and index when switching within the same edition", async () => {
    const cdn = fakeScanCdn(scanPublication({ small: 1 }))
    const storage = memoryCache()
    const store = createScanModelStore({
      caches: () => storage,
      fetcher: cdn.fetcher,
      scanBase: () => SCAN_BASE,
      runtime: RUNTIME,
    })
    for (const part of [...SCAN_PARTS, "rec-small"] as const)
      await store.download(part, "en", () => undefined)
    const runs: Run[] = []
    const sources = {
      ...scanEngineSources(store),
      runtime: () => Promise.resolve(fakeOrt(runs) as unknown as typeof Ort),
    }

    const small = await openScanEngine("en", "rec-small", undefined, sources)
    const sample = new Uint8ClampedArray(140 * 196 * 4)
    sample[0] = 255
    const smallViews = await small.embed([{ pixels: sample }])
    expect(smallViews[0]).toEqual(Float32Array.of(1, 0))
    expect(small.match(smallViews, [], 1)[0]?.card.name).toBe("en SMALL-001")
    expect(runs[0]).toMatchObject({ model: "rec-small model 1", dims: [1, 3, 196, 140] })

    closeScanEngine("rec")
    expect(await openScanEngine("en", "rec-small", undefined, sources)).toBe(small)
    const large = await openScanEngine("en", "rec", undefined, sources)
    const largeSample = new Uint8ClampedArray(224 * 312 * 4)
    largeSample[0] = 255
    const largeViews = await large.embed([{ pixels: largeSample }])
    expect(largeViews[0]).toEqual(Float32Array.of(1, 0, 0, 0))
    expect(large.match(largeViews, [], 1)[0]?.card.name).toBe("en BP01-001")
    expect(runs[1]).toMatchObject({ model: "rec model 1", dims: [1, 3, 312, 224] })
  })

  it("finds cards on the finder's square input", async () => {
    const runs: Run[] = []
    const engine = await engineWith(runs)
    const found = await engine.detect(new Uint8ClampedArray(256 * 256 * 4), 0.5)
    expect(runs[0]?.dims).toEqual([1, 3, 256, 256])
    expect(engine.detBatchSize).toBe(1)
    expect(found).toHaveLength(1)
    expect(found[0]?.quad[0]).toEqual([12, 12])
  })

  it("finds each tile in a dynamic batch using that tile's own heat and corners", async () => {
    const runs: Run[] = []
    const engine = await engineWith(runs, undefined, "n")
    const first = new Uint8ClampedArray(256 * 256 * 4)
    const second = first.slice()
    first[0] = 255
    second[1] = 255
    const found = await engine.detectBatch([first, second], 0.5)
    expect(runs).toHaveLength(1)
    expect(runs[0]?.dims).toEqual([2, 3, 256, 256])
    expect(runs[0]?.data[0]).toBe(1)
    expect(runs[0]?.data[4 * 256 * 256]).toBe(1)
    expect(found.map((boxes) => boxes[0]?.quad[0])).toEqual([
      [12, 12],
      [20, 12],
    ])
    expect(found[1]?.[0]?.quad).toContainEqual([24, 12])
  })

  it("embeds every sample, and its 180° turn when asked, in one batch and in order", async () => {
    const runs: Run[] = []
    const engine = await engineWith(runs)
    const card = (first: number, last: number) => {
      const pixels = new Uint8ClampedArray(224 * 312 * 4)
      pixels[0] = first
      pixels[pixels.length - 4] = last
      return pixels
    }
    const out = await engine.embed([
      { pixels: card(255, 0), turned: true },
      { pixels: card(0, 255) },
    ])
    expect(runs[0]?.dims).toEqual([3, 3, 312, 224])
    expect(out.map((row) => Array.from(row.subarray(0, 2)))).toEqual([
      [1, 0],
      [0, 1],
      [0, 1],
    ])
  })

  it("matches within the picked classes and judges the best card by the recogniser's calibration", async () => {
    const engine = await engineWith()
    const elfLike = Float32Array.from([0.9, 0.3, 0, 0])
    const all = engine.match([elfLike], [], 3)
    expect(all.map((match) => match.card.no)).toEqual(["BP01-001", "BP01-002", "BP01-003"])
    expect(engine.confident(all)).toBe(true)
    const dragons = engine.match([elfLike], ["dragon"], 3)
    expect(dragons.map((match) => match.card.no)).toEqual(["BP01-002", "BP01-T01"])
    expect(engine.confident(dragons)).toBe(false)
  })

  it("releases its model sessions once running work finishes, and refuses work afterwards", async () => {
    const life = { created: 0, released: 0, failOn: "" }
    const engine = await engineWith([], life)
    const running = engine.embed([{ pixels: new Uint8ClampedArray(224 * 312 * 4) }])
    engine.release()
    expect(life.released).toBe(0)
    await running
    await Promise.resolve()
    expect(life.released).toBe(2)
    await expect(engine.detect(new Uint8ClampedArray(256 * 256 * 4), 0.5)).rejects.toThrow()
  })

  it("frees the first session when the second model fails to load", async () => {
    const life = { created: 0, released: 0, failOn: "det" }
    await expect(engineWith([], life)).rejects.toThrow("bad model")
    expect(life).toMatchObject({ created: 1, released: 1 })
  })

  it("keeps one shared engine per page and releases the one it replaces", async () => {
    const life = { created: 0, released: 0, failOn: "" }
    const models = await installedModels()
    const sources = {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(fakeOrt([], life) as unknown as typeof Ort),
    }
    const jp = await openScanEngine("jp", "rec", undefined, sources)
    expect(await openScanEngine("jp", "rec", undefined, sources)).toBe(jp)
    await openScanEngine("en", "rec", undefined, sources)
    closeScanEngine()
    await openScanEngine("jp", "rec", undefined, sources)
    closeScanEngine()
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(life).toMatchObject({ created: 6, released: 6 })
  })
  it("runs both models with the WebGPU provider", async () => {
    const models = await installedModels()
    const providers: string[][] = []
    const runs: Run[] = []
    const ort = fakeOrt(runs, undefined, providers)
    const sources = {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(ort as unknown as typeof Ort),
    }
    const engine = await openScanEngine("jp", "rec", undefined, sources)
    expect(providers).toEqual([["webgpu"], ["webgpu"]])
    expect(ort.env.wasm["wasmBinary"]).toBe(models.runtime)
    expect(await engine.detect(new Uint8ClampedArray(256 * 256 * 4), 0.5)).toHaveLength(1)
  })

  it("waits for an inference to finish even when a closed replacement fails to load", async () => {
    const models = await installedModels()
    const life = { created: 0, released: 0, failOn: "" }
    const ort = fakeOrt([], life)
    const gate = Promise.withResolvers<undefined>()
    const create = ort.InferenceSession.create
    ort.InferenceSession.create = async (bytes) => {
      const session = await create(bytes)
      return {
        ...session,
        run: async (feeds) => {
          await gate.promise
          return session.run(feeds)
        },
      }
    }
    const sources = {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(ort as unknown as typeof Ort),
    }
    const first = await openScanEngine("jp", "rec", undefined, sources)
    const inference = first.detect(new Uint8ClampedArray(256 * 256 * 4), 0.5)
    const failedLoad = Promise.withResolvers<typeof models>()
    const loading = Promise.withResolvers<undefined>()
    const replacement = openScanEngine("en", "rec", undefined, {
      ...sources,
      load: () => {
        loading.resolve(undefined)
        return failedLoad.promise
      },
    })
    await loading.promise
    closeScanEngine()
    failedLoad.reject(new Error("load failed"))
    await expect(replacement).rejects.toThrow("load failed")
    let overlapped = false
    const nextOrt = fakeOrt([])
    const nextCreate = nextOrt.InferenceSession.create
    nextOrt.InferenceSession.create = (bytes, options) => {
      overlapped ||= life.released < 2
      return nextCreate(bytes, options)
    }
    const next = openScanEngine("jp", "rec", undefined, {
      ...sources,
      runtime: () => Promise.resolve(nextOrt as unknown as typeof Ort),
    })
    await new Promise((resolve) => setTimeout(resolve, 0))
    gate.resolve(undefined)
    await inference
    await next
    expect(overlapped).toBe(false)
  })

  it("reports a WebGPU session that cannot start as a start error, not a silent fallback", async () => {
    const models = await installedModels()
    const broken = {
      env: { wasm: {} as Record<string, unknown> },
      Tensor: fakeOrt([]).Tensor,
      InferenceSession: { create: () => Promise.reject(new Error("no WebGPU adapter")) },
    }
    const started = openScanEngine("jp", "rec", undefined, {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(broken as unknown as typeof Ort),
    })
    const error = await started.catch((cause: unknown) => cause)
    expect(error).toBeInstanceOf(ScanEngineStartError)
    // A failed start is not kept, so the next open tries again.
    const again = await openScanEngine("jp", "rec", undefined, {
      load: () => Promise.resolve(models),
      runtime: () => Promise.resolve(fakeOrt([]) as unknown as typeof Ort),
    }).catch(() => undefined)
    expect(again).toBeDefined()
  })
})
