import type { Fetcher } from "../cdn"
import { SnapshotError } from "../format-v3/errors"
import type { JsonObject } from "../format-v3/json"
import { rawBlobDescriptor, RawBlobStore } from "../raw-blobs"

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
    const lengths = new Map<string, number>()
    for (const file of files.values()) {
      const { sha256, bytes } = rawBlobDescriptor(file)
      const previous = lengths.get(sha256)
      if (previous !== undefined && previous !== bytes)
        throw new SnapshotError("blob-integrity", "conflicting raw lengths for the same hash")
      lengths.set(sha256, bytes)
    }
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
