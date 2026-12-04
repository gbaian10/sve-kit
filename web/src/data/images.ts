import type { LoadedSnapshot, SnapshotClient } from "./client"
import type { Row } from "./format-v3/decode"
import { SnapshotError } from "./format-v3/errors"
import { integerValue, objectValue, stringValue } from "./format-v3/json"
import { mediaImageSource } from "./image-url"
import { createLocator } from "./locator"

export interface ImageSource {
  /** The `card_l` file (or `art_s` for an illustration): every slot of 72 CSS px and above. */
  readonly src: string
  /** The `card_s` file for 28–40 px slots; absent for illustrations. */
  readonly small?: string
  readonly width: number
  readonly height: number
}
export interface ImageFace {
  readonly printingId: string
  readonly faceId: string
}
export interface ImageIndex {
  readonly cardImage: (printingId: string, faceId: string) => ImageSource | undefined
  readonly artImage?: (printingId: string, faceId: string) => ImageSource | undefined
  readonly asset: (printingId: string, faceId: string) => Row | undefined
  readonly known?: (printingId: string, faceId: string) => boolean
  readonly eager?: (printingId: string, faceId: string) => boolean
  readonly priority?: (printingId: string, faceId: string) => "high" | undefined
  readonly failed?: boolean
  readonly failedFace?: (printingId: string, faceId: string) => boolean
}
const faceKey = (printingId: string, faceId: string) => `${printingId}\u0000${faceId}`

interface MediaLookup {
  readonly printings: ReadonlyMap<string, { readonly row: Row; readonly owner: Row }>
  readonly faces: ReadonlyMap<string, Row>
  readonly locate: ReturnType<typeof createLocator>
}
const mediaLookups = new WeakMap<LoadedSnapshot, MediaLookup>()

function mediaLookup(snapshot: LoadedSnapshot): MediaLookup {
  const existing = mediaLookups.get(snapshot)
  if (existing) return existing
  const printings = new Map<string, { readonly row: Row; readonly owner: Row }>()
  const faces = new Map<string, Row>()
  for (const fragment of snapshot.bootstrap) {
    if (fragment.table !== "printing" && fragment.table !== "face") continue
    for (const row of fragment.rows) {
      const id = stringValue(row["id"])
      if (fragment.table === "printing")
        printings.set(id, { row, owner: objectValue(fragment.value["owner"]) })
      else faces.set(id, row)
    }
  }
  const lookup = {
    printings,
    faces,
    locate: createLocator(snapshot.files, new Set(["printing_image"])),
  }
  mediaLookups.set(snapshot, lookup)
  return lookup
}

/** Reject arbitrary DOM identities so retention is bounded by the snapshot's printing/face pairs. */
export function isSnapshotImageFace(snapshot: LoadedSnapshot, face: ImageFace): boolean {
  const lookup = mediaLookup(snapshot)
  const printing = lookup.printings.get(face.printingId)
  const row = lookup.faces.get(face.faceId)
  return printing !== undefined && row !== undefined && printing.row["card_id"] === row["card_id"]
}

async function readMediaFaces(
  client: SnapshotClient,
  faces: readonly ImageFace[],
  signal?: AbortSignal,
): Promise<ImageIndex> {
  const snapshot = client.snapshot()
  if (!snapshot) throw new Error("snapshot not loaded")
  const check = () => {
    if (signal?.aborted || client.snapshot()?.manifestHash !== snapshot.manifestHash)
      throw new Error("image page cancelled")
  }
  const lookup = mediaLookup(snapshot)
  const printings = new Map<string, Row>()
  const faceRows = new Map<string, Row>()
  const keys = new Set<string>()
  for (const { printingId, faceId } of faces) {
    const face = lookup.faces.get(faceId)
    if (face) faceRows.set(faceId, face)
    const printing = lookup.printings.get(printingId)
    if (!printing) continue
    printings.set(printingId, printing.row)
    const key = lookup.locate({
      table: "printing_image",
      owner: printing.owner,
      entityKey: [printingId],
      partition: "detail",
    })
    if (key) keys.add(key)
  }
  const wanted = new Set(faces.map((f) => faceKey(f.printingId, f.faceId)))
  const rows = new Map<string, FaceImage>()
  let raw = 0
  for (const key of keys) {
    check()
    raw += integerValue(snapshot.files.get(key)?.["bytes"])
    if (raw > 12 * 1024 * 1024)
      throw new SnapshotError("payload-set", "image page exceeds 12 MiB; reduce visible faces")
    for (const fragment of await client.fragments(key)) {
      if (fragment.table !== "printing_image") continue
      for (const row of fragment.rows) {
        const id = stringValue(row["printing_id"])
        const faceId = stringValue(row["face_id"])
        const key = faceKey(id, faceId)
        if (!wanted.has(key)) continue
        const printing = printings.get(id)
        const face = faceRows.get(faceId)
        if (!printing || !face) throw new Error("image bootstrap target missing")
        rows.set(key, {
          asset: row,
          source: mediaImageSource(
            client.base,
            integerValue(printing["int_id"]),
            integerValue(face["ordinal"]),
            row,
            "card",
          ),
        })
      }
    }
  }
  check()
  return indexOf(rows)
}

interface FaceImage {
  readonly asset: Row | undefined
  readonly source: ImageSource | undefined
}
const faceCaches = new WeakMap<LoadedSnapshot, Map<string, FaceImage>>()

function faceCache(snapshot: LoadedSnapshot): Map<string, FaceImage> {
  let cache = faceCaches.get(snapshot)
  if (!cache) {
    cache = new Map()
    faceCaches.set(snapshot, cache)
  }
  return cache
}

/** Synchronous URLs for every decoded face in this snapshot, including across viewer mounts. */
export function retainedImageIndex(snapshot: LoadedSnapshot): ImageIndex {
  return indexOf(faceCache(snapshot))
}

function indexOf(rows: ReadonlyMap<string, FaceImage>): ImageIndex {
  return {
    known: (printingId, faceId) => rows.has(faceKey(printingId, faceId)),
    eager: (printingId, faceId) => rows.has(faceKey(printingId, faceId)),
    asset: (printingId, faceId) => rows.get(faceKey(printingId, faceId))?.asset,
    cardImage: (printingId, faceId) => rows.get(faceKey(printingId, faceId))?.source,
  }
}

/** Retain declared faces until snapshot replacement; only missing faces need fragment decoding. */
export async function loadImagePage(
  client: SnapshotClient,
  faces: readonly ImageFace[],
  signal?: AbortSignal,
): Promise<ImageIndex> {
  const snapshot = client.snapshot()
  if (!snapshot) throw new Error("snapshot not loaded")
  const check = () => {
    if (signal?.aborted || client.snapshot()?.manifestHash !== snapshot.manifestHash)
      throw new Error("image page cancelled")
  }
  check()
  const cache = faceCache(snapshot)
  const missing = faces.filter(
    (face) =>
      isSnapshotImageFace(snapshot, face) && !cache.has(faceKey(face.printingId, face.faceId)),
  )
  if (missing.length) {
    const loaded = await readMediaFaces(client, missing, signal)
    check()
    for (const face of missing)
      cache.set(faceKey(face.printingId, face.faceId), {
        asset: loaded.asset(face.printingId, face.faceId),
        source: loaded.cardImage(face.printingId, face.faceId),
      })
  }
  const selected = new Map<string, FaceImage>()
  for (const face of faces) {
    const key = faceKey(face.printingId, face.faceId)
    const entry = cache.get(key)
    if (!entry) continue
    selected.set(key, entry)
  }
  check()
  return indexOf(selected)
}

/**
 * Several partial image indexes as one: each face is answered by the index holding its row, else
 * by one that only knows it (a failed request knows every face it can no longer bring).
 */
export function mergeImageIndexes(indexes: readonly (ImageIndex | undefined)[]): ImageIndex {
  const present = indexes.flatMap((index) => (index ? [index] : []))
  const owner = (printingId: string, faceId: string) =>
    present.find((index) => index.asset(printingId, faceId) !== undefined) ??
    present.find((index) => index.known?.(printingId, faceId) === true)
  return {
    known: (printingId, faceId) => owner(printingId, faceId) !== undefined,
    asset: (printingId, faceId) => owner(printingId, faceId)?.asset(printingId, faceId),
    cardImage: (printingId, faceId) => owner(printingId, faceId)?.cardImage(printingId, faceId),
    artImage: (printingId, faceId) => owner(printingId, faceId)?.artImage?.(printingId, faceId),
    eager: (printingId, faceId) =>
      present.some((index) => index.eager?.(printingId, faceId) === true),
    failedFace: (printingId, faceId) =>
      owner(printingId, faceId) === undefined &&
      present.some((index) => index.failedFace?.(printingId, faceId) === true),
  }
}
