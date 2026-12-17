import type { Fetcher } from "../cdn"
import type { JsonObject } from "../format-v3/json"
import { rawBlobDescriptor, RawBlobStore, rawRetentionPlan } from "../raw-blobs"

/** Search owns whole-manifest plans; raw bytes belong to the shared store. */
export class SearchBlobs {
  private readonly raw: RawBlobStore

  constructor(base: string, fetcher: Fetcher, storage?: CacheStorage) {
    this.raw = new RawBlobStore(base, fetcher, storage)
  }

  get persistent(): boolean {
    return this.raw.persistent
  }

  async retainPlan(files: ReadonlyMap<string, JsonObject>, manifestHash: string) {
    await this.raw.retain(files, manifestHash)
    return rawRetentionPlan([{ hash: manifestHash, files }])
  }

  async readAll(
    files: readonly JsonObject[],
    signal: AbortSignal,
    receive: (file: JsonObject, bytes: Uint8Array) => void,
  ): Promise<void> {
    const controller = new AbortController()
    const batchSignal = AbortSignal.any([signal, controller.signal])
    await this.raw.batch(async (read) => {
      const reads = files.map(async (file) => {
        receive(file, await read(rawBlobDescriptor(file), { signal: batchSignal }))
      })
      try {
        await Promise.all(reads)
      } catch (error) {
        // Let sibling reads settle before the closing inventory.
        controller.abort(error)
        await Promise.allSettled(reads)
        throw error
      }
    })
  }

  async read(file: JsonObject, signal: AbortSignal): Promise<Uint8Array> {
    return this.raw.read(rawBlobDescriptor(file), { signal })
  }
}
