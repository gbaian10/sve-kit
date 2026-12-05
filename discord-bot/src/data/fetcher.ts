import { createHash, randomUUID } from "node:crypto"
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises"
import path from "node:path"

import type { Fetcher } from "../../../web/src/data/cdn"

const missing = (): Response => new Response(null, { status: 404 })

/** Answers `base/<path>` from the files of an export root; nothing outside the root is readable. */
export function directoryFetcher(base: string, root: string): Fetcher {
  const prefix = `${base}/`
  const directory = path.resolve(root)
  return async (url) => {
    if (!url.startsWith(prefix)) return missing()
    let relative: string
    try {
      relative = decodeURIComponent(url.slice(prefix.length).replace(/[?#].*$/u, ""))
    } catch {
      return missing()
    }
    const file = path.resolve(directory, relative)
    if (!file.startsWith(directory + path.sep)) return missing()
    try {
      return new Response(await readFile(file), { status: 200 })
    } catch {
      return missing()
    }
  }
}

// The snapshot client strips its `raw` descriptor before calling an injected fetcher, so the hash
// comes from the content-addressed path itself; the mutable pointer files never match.
const CONTENT_ADDRESSED = /\/snapshots\/(?:blobs|manifests)\/([0-9a-f]{64})\.json(?:[?#].*)?$/u

const sha256 = (bytes: Uint8Array): string => createHash("sha256").update(bytes).digest("hex")

/**
 * Keeps content-addressed snapshot files on disk under their sha256, so a restart downloads only
 * what changed. A stored file that no longer hashes to its name is dropped and fetched again.
 */
export function diskCachedFetcher(inner: Fetcher, directory: string): Fetcher {
  return async (url, init) => {
    const hash = CONTENT_ADDRESSED.exec(url)?.[1]
    if (hash === undefined) return inner(url, init)
    const file = path.join(directory, hash)
    try {
      const stored = await readFile(file)
      if (sha256(stored) === hash) return new Response(stored, { status: 200 })
      await rm(file, { force: true })
    } catch {
      // Not stored yet (or unreadable): the source still has it.
    }
    const response = await inner(url, init)
    if (!response.ok) return response
    const bytes = new Uint8Array(await response.arrayBuffer())
    if (sha256(bytes) === hash) {
      try {
        await mkdir(directory, { recursive: true })
        // Rename is atomic, so a crash mid-write never leaves a truncated file under a valid name.
        const partial = `${file}.${randomUUID()}.tmp`
        await writeFile(partial, bytes)
        await rename(partial, file)
      } catch {
        // A full or read-only disk costs a download next time, not this answer.
      }
    }
    return new Response(bytes, { status: 200 })
  }
}
