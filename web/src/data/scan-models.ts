import {
  type DetModel,
  parseScanManifest,
  type RecModel,
  SCAN_RECOGNIZERS,
  type ScanFile,
  type ScanIndexFiles,
  type ScanManifest,
  ScanManifestError,
  type ScanRecognitionFiles,
  type ScanRecognizer,
} from "../domain/scan/manifest"
import { parseScanCards, type ScanCard } from "../domain/scan/search"
import type { Region } from "../domain/search"
import { transferDigest } from "./integrity"
import type { ScanRuntimeBinary } from "./scan-runtime"

// The card scanner's files, downloaded only when the user asks and kept in Cache Storage. Model and
// index files are named by their content hash, so a cached file is valid for as long as it exists;
// each part also keeps a record of what it installed, which keeps scanning working offline and
// across a newer publication until the user updates. The ONNX Runtime binary comes from a public
// CDN and is checked against the hash pinned in this build.

export type ScanPart = "runtime-webgpu" | "det" | ScanRecognizer
export const SCAN_PARTS: readonly ScanPart[] = ["runtime-webgpu", "det", ...SCAN_RECOGNIZERS]

export function scanPartsFor(recognizer: ScanRecognizer): readonly ScanPart[] {
  return ["runtime-webgpu", "det", recognizer]
}

export type ScanModelErrorKind = "network" | "integrity" | "quota" | "unsupported" | "missing"

export class ScanModelError extends Error {
  readonly kind: ScanModelErrorKind

  constructor(kind: ScanModelErrorKind, message: string) {
    super(message)
    this.name = "ScanModelError"
    this.kind = kind
  }
}

export interface ScanPartStatus {
  /** `update`: an older installed copy still works, and a newer one is published. */
  readonly state: "ready" | "update" | "missing"
  /** Display size of the part, using the published copy when available. */
  readonly bytes: number
  /** Estimated transfer size of the files still to download. */
  readonly missingBytes: number
  /** Whether a local copy exists, including recognisers installed for another edition. */
  readonly installed: boolean
  readonly downloadable: boolean
  /** Model version shown as `det-N`, `rec-N` or `rec-sN`; the runtime has none. */
  readonly version?: number
  /** Card data version of the recogniser's index for this edition. */
  readonly dataVersion?: string
  /** Cards in that index. */
  readonly cards?: number
  /** Bytes of that index, included in `bytes`; the rest is the model. */
  readonly indexBytes?: number
}

export interface ScanModelsStatus {
  /** `offline`: the list could not be read, so only installed parts are known. */
  readonly manifest: "ok" | "offline" | "unsupported" | "invalid"
  readonly parts: Readonly<Record<ScanPart, ScanPartStatus>>
  readonly recognizers: readonly ScanRecognizer[]
  readonly storedBytes: number
}

export function selectScanRecognizer(
  status: ScanModelsStatus | null,
  preferred: ScanRecognizer,
): ScanRecognizer {
  const available = status?.recognizers ?? []
  return available.includes(preferred) ? preferred : (available[0] ?? preferred)
}

export interface InstalledScanModels {
  readonly runtime: Uint8Array
  readonly det: { readonly model: DetModel; readonly bytes: Uint8Array }
  readonly rec: { readonly model: RecModel; readonly bytes: Uint8Array }
  readonly index: {
    readonly files: ScanIndexFiles
    readonly vectors: Int8Array
    readonly scale: Float32Array
    readonly hub: Float32Array
    readonly cards: readonly ScanCard[]
  }
}

interface RuntimeRecord {
  readonly file: string
  readonly bytes: number
  readonly sha256: string
}
interface Records {
  "runtime-webgpu"?: RuntimeRecord
  det?: DetModel
  rec?: ScanRecognitionFiles
  "rec-small"?: ScanRecognitionFiles
}

export interface ScanModelStoreOptions {
  /** Read at call time: Cache Storage is missing outside secure contexts. */
  readonly caches: () => CacheStorage
  readonly fetcher: (url: string, init?: RequestInit) => Promise<Response>
  /** Root URL of the published scan files (`…/scan`), read at call time. */
  readonly scanBase: () => string
  /** The WebGPU ONNX Runtime binary this build pins. */
  readonly runtime: ScanRuntimeBinary
}

export type ScanProgress = (got: number, total: number) => void

const CACHE = "sve-scan-models-v1"
// Cache keys only identify entries; files are fetched from the scan root of the active snapshot.
const KEY = "/scan-models/"
const recordKey = (part: ScanPart) => `${KEY}installed/${part}.json`
// Separate recogniser paths let either cache be replaced even when an index file has the same hash.
const fileKey = (part: ScanPart, file: string) =>
  `${KEY}${part === "rec-small" ? "small/" : ""}${file}`

function publishedRecognizer(manifest: ScanManifest | undefined, part: ScanRecognizer) {
  return part === "rec-small" ? manifest?.small : manifest
}
const runtimeKey = (sha256: string) => `${KEY}runtime/webgpu/${sha256}.wasm`
const SIZE_HEADER = "x-scan-bytes"

function isQuotaError(error: unknown): boolean {
  return error instanceof DOMException && error.name === "QuotaExceededError"
}

function indexList(index: ScanIndexFiles): ScanFile[] {
  return [index.vectors, index.scale, index.hub, index.cards]
}

function displayBytes(file: ScanFile): number {
  return file.storedBytes ?? file.bytes
}

function sum(
  files: readonly ScanFile[],
  size: (file: ScanFile) => number = (file) => file.bytes,
): number {
  return files.reduce((total, file) => total + size(file), 0)
}

export function createScanModelStore(options: ScanModelStoreOptions) {
  const open = () => options.caches().open(CACHE)

  async function records(cache: Cache): Promise<Records> {
    const out: Records = {}
    for (const part of SCAN_PARTS) {
      const hit = await cache.match(recordKey(part))
      if (!hit) continue
      try {
        Object.assign(out, { [part]: JSON.parse(await hit.text()) as unknown })
      } catch {
        await cache.delete(recordKey(part))
      }
    }
    return out
  }

  async function has(cache: Cache, key: string): Promise<boolean> {
    return (await cache.match(key)) !== undefined
  }

  async function missing(
    cache: Cache,
    part: ScanPart,
    files: readonly ScanFile[],
  ): Promise<number> {
    let bytes = 0
    for (const file of files)
      if (!(await has(cache, fileKey(part, file.file)))) bytes += displayBytes(file)
    return bytes
  }

  async function manifest(): Promise<
    | { readonly state: "ok"; readonly manifest: ScanManifest }
    | { readonly state: "offline" | "unsupported" | "invalid" }
  > {
    let response: Response
    try {
      response = await options.fetcher(`${options.scanBase()}/manifest.json`, { cache: "no-cache" })
    } catch {
      return { state: "offline" }
    }
    if (!response.ok) return { state: "offline" }
    try {
      return { state: "ok", manifest: parseScanManifest(await response.json()) }
    } catch (error) {
      return {
        state:
          error instanceof ScanManifestError && error.kind === "unsupported"
            ? "unsupported"
            : "invalid",
      }
    }
  }

  async function storedBytes(cache: Cache): Promise<number> {
    let total = 0
    for (const request of await cache.keys()) {
      const response = await cache.match(request)
      total += Number(response?.headers.get(SIZE_HEADER) ?? 0)
    }
    return total
  }

  async function status(edition: Region): Promise<ScanModelsStatus> {
    const cache = await open()
    const [listed, installed] = await Promise.all([manifest(), records(cache)])
    const published = listed.state === "ok" ? listed.manifest : undefined

    const pin = options.runtime
    const have = installed["runtime-webgpu"]
    const current = have?.sha256 === pin.sha256 && (await has(cache, runtimeKey(pin.sha256)))
    const runtime: ScanPartStatus = {
      state: current ? "ready" : have ? "update" : "missing",
      bytes: pin.bytes,
      installed: have !== undefined,
      downloadable: published !== undefined,
      missingBytes: current ? 0 : pin.bytes,
    }

    interface Copy {
      readonly files: ScanFile[]
      readonly version: number
      readonly index?: ScanIndexFiles
    }
    const describe = (copy: Copy) => ({
      bytes: sum(copy.files, displayBytes),
      version: copy.version,
      ...(copy.index
        ? {
            dataVersion: copy.index.dataVersion,
            cards: copy.index.count,
            indexBytes: sum(indexList(copy.index), displayBytes),
          }
        : {}),
    })
    const describePart = async (
      part: ScanPart,
      want: Copy | undefined,
      have: Copy | undefined,
      installed: boolean,
    ): Promise<ScanPartStatus> => {
      const haveReady = have !== undefined && (await missing(cache, part, have.files)) === 0
      if (want) {
        const lacking = await missing(cache, part, want.files)
        // Scanning reads the installed record, so the files alone do not make the published copy ready.
        const current =
          have !== undefined &&
          have.files.length === want.files.length &&
          have.files.every((file, at) => file.sha256 === want.files[at]?.sha256)
        const state = lacking === 0 && current ? "ready" : haveReady ? "update" : "missing"
        return { state, installed, downloadable: true, missingBytes: lacking, ...describe(want) }
      }
      const cached = { installed, downloadable: false, missingBytes: 0 }
      if (have && haveReady) return { state: "ready", ...cached, ...describe(have) }
      return { state: "missing", ...cached, bytes: 0 }
    }

    const det = await describePart(
      "det",
      published && { files: [published.det], version: published.det.version },
      installed.det && { files: [installed.det], version: installed.det.version },
      installed.det !== undefined,
    )
    const recCopy = (recognizer: ScanRecognitionFiles | undefined): Copy | undefined => {
      const index = recognizer?.index[edition]
      if (!recognizer || !index) return undefined
      return {
        files: [recognizer.rec, ...indexList(index)],
        version: recognizer.rec.version,
        index,
      }
    }
    const recStatus = (part: ScanRecognizer) =>
      describePart(
        part,
        recCopy(publishedRecognizer(published, part)),
        recCopy(installed[part]),
        installed[part] !== undefined,
      )
    const [rec, small] = await Promise.all([recStatus("rec"), recStatus("rec-small")])
    const parts = { "runtime-webgpu": runtime, det, rec, "rec-small": small }
    return {
      manifest: listed.state,
      parts,
      recognizers: SCAN_RECOGNIZERS.filter((part) =>
        published
          ? publishedRecognizer(published, part) !== undefined
          : parts[part].state === "ready",
      ),
      storedBytes: await storedBytes(cache),
    }
  }

  async function fetchFile(
    url: string,
    expected: { readonly bytes: number; readonly sha256?: string },
    onBytes: (got: number) => void,
    signal: AbortSignal | undefined,
  ): Promise<Uint8Array> {
    let response: Response
    try {
      response = await options.fetcher(url, signal ? { signal } : {})
    } catch (error) {
      if (signal?.aborted) throw error
      throw new ScanModelError("network", error instanceof Error ? error.message : "fetch failed")
    }
    if (!response.ok)
      throw new ScanModelError("network", `HTTP ${String(response.status)} for ${url}`)
    const chunks: Uint8Array[] = []
    let got = 0
    try {
      if (response.body) {
        const reader = response.body.getReader()
        for (;;) {
          const chunk = await reader.read()
          if (chunk.done) break
          chunks.push(chunk.value)
          got += chunk.value.length
          onBytes(got)
        }
      } else {
        const whole = new Uint8Array(await response.arrayBuffer())
        chunks.push(whole)
        got = whole.length
        onBytes(got)
      }
    } catch (error) {
      if (signal?.aborted) throw error
      throw new ScanModelError("network", error instanceof Error ? error.message : "body failed")
    }
    const bytes = new Uint8Array(got)
    let offset = 0
    for (const chunk of chunks) {
      bytes.set(chunk, offset)
      offset += chunk.length
    }
    if (bytes.length !== expected.bytes)
      throw new ScanModelError(
        "integrity",
        `${url}: ${String(bytes.length)} bytes, expected ${String(expected.bytes)}`,
      )
    if (
      expected.sha256 !== undefined &&
      (await transferDigest(bytes)) !== `sha256:${expected.sha256}`
    )
      throw new ScanModelError("integrity", `${url}: SHA-256 does not match`)
    return bytes
  }

  /** Tries each CDN in turn, but only when a download cannot be made at all; a wrong file is refused. */
  async function fetchRuntime(
    pin: ScanRuntimeBinary,
    onBytes: (got: number) => void,
    signal: AbortSignal | undefined,
  ): Promise<Uint8Array> {
    let failure: ScanModelError | undefined
    for (const url of pin.urls) {
      try {
        return await fetchFile(url, pin, onBytes, signal)
      } catch (error) {
        if (signal?.aborted) throw error
        if (!(error instanceof ScanModelError) || error.kind !== "network") throw error
        failure = error
      }
    }
    throw failure ?? new ScanModelError("network", "no CDN address for the runtime")
  }

  async function put(cache: Cache, key: string, body: Uint8Array | string): Promise<void> {
    const bytes = typeof body === "string" ? new TextEncoder().encode(body) : body
    try {
      await cache.put(
        key,
        // Install records are not model data, so they do not count toward the stored size.
        new Response(
          bytes as Uint8Array<ArrayBuffer>,
          typeof body === "string" ? {} : { headers: { [SIZE_HEADER]: String(bytes.length) } },
        ),
      )
    } catch (error) {
      if (isQuotaError(error)) throw new ScanModelError("quota", "device storage is full")
      throw error
    }
  }

  function installedKeys(installed: Records, part: ScanPart): string[] {
    if (part === "runtime-webgpu") {
      const runtime = installed[part]
      return runtime ? [runtimeKey(runtime.sha256)] : []
    }
    if (part === "det") {
      const det = installed[part]
      return det ? [fileKey(part, det.file)] : []
    }
    const recognizer = installed[part]
    if (!recognizer) return []
    return [recognizer.rec, ...Object.values(recognizer.index).flatMap(indexList)].map((file) =>
      fileKey(part, file.file),
    )
  }

  /** Downloads whatever the part lacks, verifies it, then switches the part over and drops its old files. */
  async function download(
    part: ScanPart,
    edition: Region,
    onProgress: ScanProgress,
    signal?: AbortSignal,
  ): Promise<void> {
    const cache = await open()
    // Files this attempt stored; a failure removes the ones no install record uses, so nothing is
    // left behind that the delete buttons cannot reach.
    const added: string[] = []
    const fetchInto = async (
      key: string,
      url: string,
      file: { bytes: number; sha256?: string },
      onBytes: (got: number) => void,
    ) => {
      if (await has(cache, key)) return
      const body = await fetchFile(url, file, onBytes, signal)
      added.push(key)
      await put(cache, key, body)
    }
    try {
      if (part === "runtime-webgpu") {
        const pin = options.runtime
        const key = runtimeKey(pin.sha256)
        onProgress(0, pin.bytes)
        const have = (await records(cache))["runtime-webgpu"]
        if (have?.sha256 !== pin.sha256 || !(await has(cache, key))) {
          const body = await fetchRuntime(
            pin,
            (got) => {
              onProgress(got, pin.bytes)
            },
            signal,
          )
          added.push(key)
          await put(cache, key, body)
        }
        onProgress(pin.bytes, pin.bytes)
        const record: RuntimeRecord = { file: pin.file, bytes: pin.bytes, sha256: pin.sha256 }
        await put(cache, recordKey(part), JSON.stringify(record))
        if (have && have.sha256 !== pin.sha256) await cache.delete(runtimeKey(have.sha256))
        return
      }
      const listed = await manifest()
      if (listed.state === "unsupported")
        throw new ScanModelError("unsupported", "the scan list needs a newer site")
      if (listed.state !== "ok") throw new ScanModelError("network", "the scan list is unavailable")
      const published = listed.manifest
      const recognizer = part === "det" ? undefined : publishedRecognizer(published, part)
      const index = recognizer?.index[edition]
      const files =
        part === "det"
          ? [published.det]
          : recognizer && index && [recognizer.rec, ...indexList(index)]
      if (!files)
        throw new ScanModelError("missing", `no ${edition} card index is published for ${part}`)
      const total = sum(files)
      let done = 0
      onProgress(0, total)
      for (const file of files) {
        await fetchInto(
          fileKey(part, file.file),
          `${options.scanBase()}/${file.file}`,
          file,
          (got) => {
            onProgress(done + got, total)
          },
        )
        done += file.bytes
        onProgress(done, total)
      }
      const installed = await records(cache)
      const before = installedKeys(installed, part)
      if (part === "det") await put(cache, recordKey(part), JSON.stringify(published.det))
      else if (recognizer && index) {
        // Another edition's index stays only while it was built for the same recogniser.
        const previous = installed[part]
        const other = previous?.rec.sha256 === recognizer.rec.sha256 ? previous.index : {}
        const record: ScanRecognitionFiles = {
          rec: recognizer.rec,
          index: { ...other, [edition]: index },
        }
        await put(cache, recordKey(part), JSON.stringify(record))
      }
      const after = new Set(installedKeys(await records(cache), part))
      for (const key of before) if (!after.has(key)) await cache.delete(key)
    } catch (error) {
      const keep = new Set(installedKeys(await records(cache), part))
      for (const key of added) if (!keep.has(key)) await cache.delete(key)
      throw error
    }
  }

  async function remove(part: ScanPart): Promise<void> {
    const cache = await open()
    for (const key of installedKeys(await records(cache), part)) await cache.delete(key)
    await cache.delete(recordKey(part))
  }

  async function removeAll(): Promise<void> {
    await options.caches().delete(CACHE)
  }

  async function read(cache: Cache, key: string): Promise<Uint8Array> {
    const hit = await cache.match(key)
    if (!hit) throw new ScanModelError("missing", `${key} is not on this device`)
    return new Uint8Array(await hit.arrayBuffer())
  }

  /** The installed models for one card edition, read from the device only. */
  async function load(edition: Region, recognizer: ScanRecognizer): Promise<InstalledScanModels> {
    const cache = await open()
    const installed = await records(cache)
    const rec = installed[recognizer]
    const index = rec?.index[edition]
    // The runtime must be the pinned build this site's JavaScript was bundled with.
    const pin = options.runtime
    if (installed["runtime-webgpu"]?.sha256 !== pin.sha256 || !installed.det || !rec || !index)
      throw new ScanModelError("missing", "scan models are not downloaded")
    const [runtime, det, recBytes, vectors, scale, hub, cards] = await Promise.all([
      read(cache, runtimeKey(pin.sha256)),
      read(cache, fileKey("det", installed.det.file)),
      read(cache, fileKey(recognizer, rec.rec.file)),
      read(cache, fileKey(recognizer, index.vectors.file)),
      read(cache, fileKey(recognizer, index.scale.file)),
      read(cache, fileKey(recognizer, index.hub.file)),
      read(cache, fileKey(recognizer, index.cards.file)),
    ])
    // Copies keep the typed views aligned whatever offset the cache hands back.
    return {
      runtime,
      det: { model: installed.det, bytes: det },
      rec: { model: rec.rec, bytes: recBytes },
      index: {
        files: index,
        vectors: new Int8Array(vectors.slice().buffer),
        scale: new Float32Array(scale.slice().buffer),
        hub: new Float32Array(hub.slice().buffer),
        cards: parseScanCards(JSON.parse(new TextDecoder().decode(cards)), index.count),
      },
    }
  }

  return { status, download, remove, removeAll, load }
}

export type ScanModelStore = ReturnType<typeof createScanModelStore>
