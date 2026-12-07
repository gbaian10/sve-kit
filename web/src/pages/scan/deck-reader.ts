import {
  type Box,
  deckTiles,
  lyingSideways,
  mergeDeckBoxes,
  placeTileFinds,
  placeWholeFinds,
  turnedQuarter,
  wholeTile,
} from "../../domain/scan/deck-detect"
import {
  chooseReading,
  type DeckCard,
  guessFromDeck,
  withoutMarks,
  withPrinting,
} from "../../domain/scan/deck-read"
import { finishScores, pickFinish } from "../../domain/scan/finish"
import { type Pixels, warpQuad } from "../../domain/scan/geometry"
import type { Quad } from "../../domain/scan/tensor"
import type { ScanEngine } from "./engine"
import { finishReaderFor } from "./finish-reader"

// Reads every card of one deck photo with the shared engine. The rules (tiling, merging, which
// reading wins, same-deck guesses) live in domain/scan; this file moves pixels.

/** Long side the photo is scaled down to: enough for 50 cards, small enough for a phone. */
const MAX_SIDE = 2400
const FIND_THRESHOLD = 0.35
const CANDIDATES = 6
/** Cards recognised per inference batch (each as four samples). */
const BATCH = 8

export class PhotoError extends Error {
  readonly kind: "not-image" | "cannot-decode"
  readonly type: string

  constructor(kind: "not-image" | "cannot-decode", type: string) {
    super(kind)
    this.name = "PhotoError"
    this.kind = kind
    this.type = type
  }
}

export type DeckProgress =
  | { readonly phase: "finding"; readonly pct: number }
  | { readonly phase: "reading"; readonly done: number; readonly total: number }

function context(element: HTMLCanvasElement): CanvasRenderingContext2D {
  const ctx = element.getContext("2d", { willReadFrequently: true })
  if (!ctx) throw new Error("2D canvas is unavailable")
  return ctx
}

async function decode(blob: Blob): Promise<CanvasImageSource & { width: number; height: number }> {
  try {
    return await createImageBitmap(blob)
  } catch {
    // An <img> reads a few formats createImageBitmap does not; neither reads HEIC on desktop Chrome.
    return await new Promise((resolve, reject) => {
      const url = URL.createObjectURL(blob)
      const image = new Image()
      image.onload = () => {
        URL.revokeObjectURL(url)
        resolve(image)
      }
      image.onerror = () => {
        URL.revokeObjectURL(url)
        reject(new PhotoError("cannot-decode", blob.type || "?"))
      }
      image.src = url
    })
  }
}

/** A picked, pasted or dropped file as a canvas no larger than the reader needs. */
export async function photoFromBlob(blob: Blob | null | undefined): Promise<HTMLCanvasElement> {
  if (!blob || !blob.type.startsWith("image/")) throw new PhotoError("not-image", blob?.type ?? "")
  const image = await decode(blob)
  const k = Math.min(1, MAX_SIDE / Math.max(image.width, image.height))
  const canvas = document.createElement("canvas")
  canvas.width = Math.round(image.width * k)
  canvas.height = Math.round(image.height * k)
  const ctx = context(canvas)
  ctx.imageSmoothingQuality = "high"
  ctx.drawImage(image, 0, 0, canvas.width, canvas.height)
  return canvas
}

async function findCards(
  engine: ScanEngine,
  photo: HTMLCanvasElement,
  onProgress: (progress: DeckProgress) => void,
): Promise<Box[]> {
  const size = engine.det.input
  const tileCanvas = document.createElement("canvas")
  tileCanvas.width = size
  tileCanvas.height = size
  const ctx = context(tileCanvas)
  ctx.imageSmoothingQuality = "high"
  const { width, height } = photo
  const batchSize = engine.detBatchSize
  const batchCanvas = document.createElement("canvas")
  batchCanvas.width = size
  batchCanvas.height = size * batchSize
  const batchCtx = batchSize > 1 ? context(batchCanvas) : ctx
  const bytesPerTile = size * size * 4
  const tiles = [...deckTiles(width, height), null]
  const boxes: Box[] = []
  for (let start = 0; start < tiles.length; start += batchSize) {
    const batch = tiles.slice(start, start + batchSize)
    for (const [slot, tile] of batch.entries()) {
      if (tile) {
        ctx.drawImage(photo, tile.x, tile.y, tile.side, tile.side, 0, 0, size, size)
      } else {
        // The whole photo on its average colour catches cards too big for the tiles.
        const whole = wholeTile(width, height)
        ctx.drawImage(photo, 0, 0, width, height, 0, 0, 1, 1)
        const [r = 0, g = 0, b = 0] = ctx.getImageData(0, 0, 1, 1).data
        ctx.fillStyle = `rgb(${String(r)} ${String(g)} ${String(b)})`
        ctx.fillRect(0, 0, size, size)
        const k = size / whole.side
        ctx.drawImage(photo, -whole.x * k, -whole.y * k, width * k, height * k)
      }
      if (batchCtx !== ctx) {
        // Copy at 1:1 so a strip uses the same resampling and alpha compositing as a single tile.
        batchCtx.clearRect(0, slot * size, size, size)
        batchCtx.drawImage(tileCanvas, 0, slot * size)
      }
    }
    const strip = batchCtx.getImageData(0, 0, size, batch.length * size).data
    const finds = await engine.detectBatch(
      batch.map((_, slot) => strip.subarray(slot * bytesPerTile, (slot + 1) * bytesPerTile)),
      FIND_THRESHOLD,
    )
    batch.forEach((tile, slot) => {
      const found = finds[slot] ?? []
      boxes.push(
        ...(tile ? placeTileFinds(found, tile, size) : placeWholeFinds(found, width, height, size)),
      )
    })
    const done = start + batch.length
    if (start % 8 === 0 && done < tiles.length) {
      onProgress({ phase: "finding", pct: Math.round((done / tiles.length) * 100) })
      await new Promise((resolve) => setTimeout(resolve, 0))
    }
  }
  return mergeDeckBoxes(boxes)
}

/** Every card in the photo, in reading order, with its candidates and status. */
export async function readDeckPhoto(
  engine: ScanEngine,
  photo: HTMLCanvasElement,
  classes: readonly string[],
  onProgress: (progress: DeckProgress) => void,
): Promise<DeckCard[]> {
  onProgress({ phase: "finding", pct: 0 })
  const boxes = await findCards(engine, photo, onProgress)
  const pixels = context(photo).getImageData(0, 0, photo.width, photo.height)
  const { width, height } = engine.cardSize
  const cards: DeckCard[] = []
  const sidewaysCrops = new Set<Quad>()
  for (let start = 0; start < boxes.length; start += BATCH) {
    const part = boxes.slice(start, start + BATCH)
    const crops = part.map((box) => ({
      upright: warpQuad(pixels, box.quad, width, height),
      sideways: warpQuad(pixels, turnedQuarter(box.quad), width, height),
    }))
    const views = await engine.embed(
      crops.flatMap((crop) => [
        { pixels: crop.upright, turned: true },
        { pixels: crop.sideways, turned: true },
      ]),
    )
    part.forEach((box, k) => {
      const view = (j: number) => views[4 * k + j] ?? new Float32Array(0)
      const upright = engine.match([view(0), view(1)], classes, CANDIDATES)
      const sideways = lyingSideways(box.quad)
        ? engine.match([view(2), view(3)], classes, CANDIDATES)
        : null
      const turned = chooseReading(upright, sideways) === "sideways"
      const alts = turned && sideways ? sideways : upright
      if (turned) sidewaysCrops.add(box.quad)
      const crop = crops[k]
      cards.push({
        quad: box.quad,
        crop: (turned ? crop?.sideways : crop?.upright) ?? new Uint8ClampedArray(0),
        alts,
        pick: alts[0]?.card ?? null,
        status: engine.confident(alts) ? "ok" : "unsure",
        gap: 0,
      })
    })
    onProgress({
      phase: "reading",
      done: Math.min(boxes.length, start + BATCH),
      total: boxes.length,
    })
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
  return withFinishes(engine, guessFromDeck(withoutMarks(cards)), pixels, sidewaysCrops)
}

/**
 * Each pick as the printing whose frame colours match its crop. The candidate of
 * that card shows the same printing, so confirming it in the picker keeps it.
 */
async function withFinishes(
  engine: ScanEngine,
  cards: DeckCard[],
  pixels: Pixels,
  sidewaysCrops: ReadonlySet<Quad>,
): Promise<DeckCard[]> {
  const reader = finishReaderFor(engine)
  const { width, height } = engine.cardSize
  return Promise.all(
    cards.map(async (card) => {
      const group = card.pick && reader.group(card.pick)
      if (!card.pick || !group) return card
      const references = await reader.loaded(group)
      if (!references) return card
      // Let the page paint between card checks when cached references resolve together.
      await new Promise((resolve) => setTimeout(resolve, 0))
      const quad = sidewaysCrops.has(card.quad) ? turnedQuarter(card.quad) : card.quad
      const result = finishScores(references, { data: card.crop, width, height }, undefined, {
        pixels,
        quad,
      })
      const pick = result ? pickFinish(group, result.scores, card.pick) : card.pick
      return pick === card.pick ? card : withPrinting(card, pick)
    }),
  )
}

/** The photo with each card's box and number; `colourOf` picks the box colour. */
export function drawDeckBoxes(
  canvas: HTMLCanvasElement,
  photo: HTMLCanvasElement,
  cards: readonly (DeckCard | null)[],
  colourOf: (card: DeckCard) => string,
): void {
  const k = Math.min(1, 1400 / photo.width)
  canvas.width = Math.round(photo.width * k)
  canvas.height = Math.round(photo.height * k)
  const ctx = context(canvas)
  ctx.drawImage(photo, 0, 0, canvas.width, canvas.height)
  const plate = getComputedStyle(canvas).getPropertyValue("--camera-chip").trim()
  const font = Math.max(14, canvas.width / 60)
  ctx.lineWidth = Math.max(2, canvas.width / 500)
  ctx.font = `bold ${String(font)}px system-ui`
  cards.forEach((card, at) => {
    if (!card) return
    ctx.strokeStyle = colourOf(card)
    ctx.beginPath()
    card.quad.forEach(([x, y], i) => {
      if (i) ctx.lineTo(x * k, y * k)
      else ctx.moveTo(x * k, y * k)
    })
    ctx.closePath()
    ctx.stroke()
    const label = String(at + 1)
    const tx = card.quad[0][0] * k + 4
    const ty = card.quad[0][1] * k + font
    // A dark plate under the coloured number, so it reads on any photo.
    ctx.fillStyle = plate
    ctx.fillRect(tx - 2, ty - font + 1, ctx.measureText(label).width + 4, font + 2)
    ctx.fillStyle = ctx.strokeStyle
    ctx.fillText(label, tx, ty)
  })
}

/** One straightened card as an image URL for the picker. */
export function cropUrl(card: DeckCard, width: number, height: number): string {
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  context(canvas).putImageData(new ImageData(new Uint8ClampedArray(card.crop), width, height), 0, 0)
  return canvas.toDataURL()
}
