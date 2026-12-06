import type * as Ort from "onnxruntime-web/webgpu"

import {
  appScanModels,
  type InstalledScanModels,
  type ScanModelStore,
  type ScanPart,
} from "../../data/scan"
import { createIndexDots } from "../../domain/scan/dots"
import type { DetModel, ScanRecognizer } from "../../domain/scan/manifest"
import {
  type CardMatch,
  classMask,
  isConfident,
  matchCards,
  type ScanIndex,
} from "../../domain/scan/search"
import { decodeDetections, type Detection, writeSample } from "../../domain/scan/tensor"
import type { Region } from "../../domain/search"

// One recogniser per page load, shared by the single-card and deck screens, so the models are read
// and compiled once.

const DECK_DET_BATCH_SIZE = 8

interface ScanSample {
  /** RGBA pixels of a straightened card, `rec.width` × `rec.height`. */
  readonly pixels: Uint8ClampedArray
  /** Also read it turned 180°, for cards facing the other way. */
  readonly turned?: boolean
}

export interface ScanEngine {
  readonly edition: Region
  readonly det: DetModel
  readonly detBatchSize: number
  readonly index: ScanIndex
  /** Card size the recogniser reads, in pixels. */
  readonly cardSize: { readonly width: number; readonly height: number }
  /** Finds cards in `det.input` × `det.input` RGBA pixels; quads are in those pixels. */
  detect(pixels: Uint8ClampedArray, threshold: number): Promise<Detection[]>
  /** Up to `detBatchSize` tiles per call, returning one list of finds per tile in order. */
  detectBatch(pixels: readonly Uint8ClampedArray[], threshold: number): Promise<Detection[][]>
  /** One embedding per sample (and per turn), in order: [sample0, sample0 turned, sample1, …]. */
  embed(samples: readonly ScanSample[]): Promise<Float32Array[]>
  /** The best `limit` different cards for the views of one crop, within the picked classes. */
  match(views: readonly Float32Array[], classes: readonly string[], limit: number): CardMatch[]
  /** Whether the best match counts as recognised, by the recogniser's own calibration. */
  confident(matches: readonly CardMatch[]): boolean
  /** Frees both model sessions once running inferences finish; later calls reject. */
  release(): void
  /** Resolves once both sessions are freed, so the next engine never overlaps with this one. */
  readonly freed: Promise<void>
}

export class ScanEngineStartError extends Error {
  constructor(cause: unknown) {
    super(cause instanceof Error ? cause.message : "scan engine failed to start", { cause })
    this.name = "ScanEngineStartError"
  }
}

export type ScanEngineStage = "reading" | "starting"

async function createScanEngine(
  edition: Region,
  models: InstalledScanModels,
  ort: typeof Ort,
): Promise<ScanEngine> {
  ort.env.wasm.wasmBinary = models.runtime
  // The WebGPU build needs one WASM thread on this site, which lacks cross-origin isolation.
  ort.env.wasm.numThreads = 1
  const options = { executionProviders: ["webgpu"] }
  // ONNX Runtime keeps each session's native memory until it is released, not until it is dropped.
  const sessions: Ort.InferenceSession[] = []
  const { promise: freed, resolve: resolveFreed } = Promise.withResolvers<undefined>()
  const free = async () => {
    await Promise.allSettled(sessions.map((session) => session.release()))
    resolveFreed(undefined)
  }
  let recSession: Ort.InferenceSession
  let detSession: Ort.InferenceSession
  try {
    recSession = await ort.InferenceSession.create(models.rec.bytes, options)
    sessions.push(recSession)
    detSession = await ort.InferenceSession.create(models.det.bytes, options)
    sessions.push(detSession)
    for (const [session, name] of [
      [detSession, "heat"],
      [detSession, "corners"],
      [recSession, "embedding"],
    ] as const)
      if (!session.outputNames.includes(name)) throw new Error(`model output ${name} is missing`)
  } catch (error) {
    await free()
    throw new ScanEngineStartError(error)
  }
  const life = { running: 0, released: false }
  const isReleased = () => life.released
  const guarded = async <T>(work: () => Promise<T>): Promise<T> => {
    if (life.released) throw new Error("scan engine was released")
    life.running += 1
    try {
      return await work()
    } finally {
      life.running -= 1
      // Read through a call: release() may have run while the work awaited.
      if (isReleased() && life.running === 0) void free()
    }
  }
  const det = models.det.model
  const rec = models.rec.model
  const detInput = detSession.inputMetadata.find((input) => input.name === "image")
  const detBatchSize =
    detInput?.isTensor && typeof detInput.shape[0] === "string" ? DECK_DET_BATCH_SIZE : 1
  const detSampleSize = 3 * det.input * det.input
  const grid = det.input / det.stride
  const cells = grid * grid
  let detBuffer: Float32Array | undefined
  const detectBatch = (pixels: readonly Uint8ClampedArray[], threshold: number) =>
    guarded(async () => {
      if (pixels.length === 0 || pixels.length > detBatchSize)
        throw new RangeError("card finder batch size is out of range")
      const length = pixels.length * detSampleSize
      const buffer = detBuffer && detBuffer.length >= length ? detBuffer : new Float32Array(length)
      // A camera inference can overlap a deck inference while switching screens.
      detBuffer = undefined
      try {
        for (const [slot, sample] of pixels.entries()) writeSample(sample, buffer, slot)
        const out = await detSession.run({
          image: new ort.Tensor("float32", buffer.subarray(0, length), [
            pixels.length,
            3,
            det.input,
            det.input,
          ]),
        })
        const heat = out["heat"]?.data as Float32Array | undefined
        const corners = out["corners"]?.data as Float32Array | undefined
        if (!heat || !corners) throw new Error("card finder returned no output")
        return pixels.map((_, slot) =>
          decodeDetections(
            heat.subarray(slot * cells, (slot + 1) * cells),
            corners.subarray(slot * 8 * cells, (slot + 1) * 8 * cells),
            grid,
            det.stride,
            threshold,
            det.grow,
          ),
        )
      } finally {
        detBuffer ??= buffer
      }
    })
  const plane = rec.width * rec.height
  const index: ScanIndex = {
    dim: rec.dim,
    vectors: models.index.vectors,
    scale: models.index.scale,
    hub: models.index.hub,
    cards: models.index.cards,
    scoring: rec.scoring,
    dots: createIndexDots(models.index.vectors, rec.dim),
  }
  let mask: { readonly key: string; readonly rows: Uint8Array | null } = { key: "", rows: null }
  return {
    edition,
    det,
    detBatchSize,
    index,
    cardSize: { width: rec.width, height: rec.height },
    detect: async (pixels, threshold) => (await detectBatch([pixels], threshold))[0] ?? [],
    detectBatch,
    embed: (samples) =>
      guarded(async () => {
        const count = samples.reduce((n, sample) => n + (sample.turned ? 2 : 1), 0)
        const batch = new Float32Array(count * 3 * plane)
        let slot = 0
        for (const sample of samples) {
          writeSample(sample.pixels, batch, slot)
          slot += 1
          if (sample.turned) {
            writeSample(sample.pixels, batch, slot, true)
            slot += 1
          }
        }
        const out = await recSession.run({
          image: new ort.Tensor("float32", batch, [count, 3, rec.height, rec.width]),
        })
        const embedding = out["embedding"]
        if (!embedding) throw new Error("recogniser returned no output")
        const data = embedding.data as Float32Array
        return Array.from({ length: count }, (_, at) =>
          data.subarray(at * rec.dim, (at + 1) * rec.dim),
        )
      }),
    match(views, classes, limit) {
      const key = classes.join(",")
      if (mask.key !== key) mask = { key, rows: classMask(index.cards, classes) }
      return matchCards(index, views, mask.rows, limit)
    },
    confident: (matches) => isConfident(matches, rec.scoring),
    release() {
      if (life.released) return
      life.released = true
      if (life.running === 0) void free()
    },
    freed,
  }
}

let shared: {
  readonly edition: Region
  readonly recognizer: ScanRecognizer
  readonly engine: Promise<ScanEngine>
} | null = null
// The engine being replaced; its sessions must be freed before a new one is created.
let retiring: Promise<void> = Promise.resolve()

export interface ScanEngineSources {
  readonly load: (edition: Region, recognizer: ScanRecognizer) => Promise<InstalledScanModels>
  readonly runtime: () => Promise<typeof Ort>
}

/** Models from `store`, ONNX Runtime from the public CDN build this site pins (see data/scan-runtime). */
export function scanEngineSources(store: ScanModelStore = appScanModels): ScanEngineSources {
  return {
    load: (edition, recognizer) => store.load(edition, recognizer),
    runtime: () => import("onnxruntime-web/webgpu"),
  }
}

const appSources = scanEngineSources()

function retire(engine: Promise<ScanEngine>): Promise<void> {
  // A replacement may fail before older inferences finish; keep their retirement in the barrier.
  return Promise.all([
    retiring,
    engine.then(
      async (built) => {
        built.release()
        await built.freed
      },
      () => undefined,
    ),
  ]).then(() => undefined)
}

/**
 * The page's engine for a card edition and recogniser, built from the models on this device.
 */
export function openScanEngine(
  edition: Region,
  recognizer: ScanRecognizer,
  onStage: (stage: ScanEngineStage) => void = () => undefined,
  sources: ScanEngineSources = appSources,
): Promise<ScanEngine> {
  if (shared?.edition === edition && shared.recognizer === recognizer) return shared.engine
  if (shared) retiring = retire(shared.engine)
  const waitFor = retiring
  const engine = (async () => {
    onStage("reading")
    const models = await sources.load(edition, recognizer)
    onStage("starting")
    await waitFor
    return createScanEngine(edition, models, await sources.runtime())
  })()
  shared = { edition, recognizer, engine }
  // A failed start must not stick: the next open tries again (for example after a download).
  engine.catch(() => {
    if (shared?.engine === engine) shared = null
  })
  return engine
}

/** Releases the shared engine when one of its parts changes. */
export function closeScanEngine(part?: ScanPart): void {
  if (!shared) return
  if (part === "rec-small" || part === "rec") {
    if (part !== shared.recognizer) return
  }
  retiring = retire(shared.engine)
  shared = null
}
