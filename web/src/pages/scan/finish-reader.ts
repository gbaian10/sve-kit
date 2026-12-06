import { loadScanCardImage, scanCardImage } from "../../data/scan"
import {
  FINISH_HEIGHT,
  FINISH_WIDTH,
  finishGroups,
  finishKey,
  type FinishReference,
  finishReference,
} from "../../domain/scan/finish"
import type { ScanCard } from "../../domain/scan/search"
import type { ScanEngine } from "./engine"

/** RGBA pixels of a printing face's official image at the finish check's resolution. */
export type ImageLoader = (card: ScanCard) => Promise<Uint8ClampedArray>

async function loadImagePixels(card: ScanCard): Promise<Uint8ClampedArray> {
  const bitmap = await createImageBitmap(await loadScanCardImage(card.imageId, card.face))
  try {
    const canvas = document.createElement("canvas")
    canvas.width = FINISH_WIDTH
    canvas.height = FINISH_HEIGHT
    const context = canvas.getContext("2d", { willReadFrequently: true })
    if (!context) throw new Error("2D canvas is unavailable")
    context.drawImage(bitmap, 0, 0, FINISH_WIDTH, FINISH_HEIGHT)
    return context.getImageData(0, 0, FINISH_WIDTH, FINISH_HEIGHT).data
  } finally {
    bitmap.close()
  }
}

export class FinishReader {
  private readonly groups: Map<string, ScanCard[]>
  private readonly done = new Map<string, FinishReference | null>()
  private readonly pending = new Map<string, Promise<FinishReference | null>>()
  private readonly load: ImageLoader

  constructor(cards: readonly ScanCard[], load: ImageLoader = loadImagePixels) {
    this.groups = finishGroups(cards)
    this.load = load
  }

  /** The printings that share `card`'s art, when there is more than one. */
  group(card: ScanCard): readonly ScanCard[] | undefined {
    return this.groups.get(finishKey(card))
  }

  /** The group's references if every image is read; otherwise starts reading and returns null. */
  ready(group: readonly ScanCard[]): FinishReference[] | null {
    const finishes: FinishReference[] = []
    let missing = false
    for (const card of group) {
      const finish = this.done.get(scanCardImage(card.imageId, card.face))
      if (finish) finishes.push(finish)
      else {
        missing = true
        if (finish === undefined) void this.read(card)
      }
    }
    return missing ? null : finishes
  }

  /** The group's references once read; null when any image cannot be read. */
  async loaded(group: readonly ScanCard[]): Promise<FinishReference[] | null> {
    const finishes = await Promise.all(group.map((card) => this.read(card)))
    return finishes.every((finish): finish is FinishReference => finish !== null) ? finishes : null
  }

  private read(card: ScanCard): Promise<FinishReference | null> {
    const url = scanCardImage(card.imageId, card.face)
    const known = this.done.get(url)
    if (known !== undefined) return Promise.resolve(known)
    let reading = this.pending.get(url)
    if (!reading) {
      reading = this.load(card).then(finishReference, () => null)
      reading = reading.then((finish) => {
        this.done.set(url, finish)
        this.pending.delete(url)
        return finish
      })
      this.pending.set(url, reading)
    }
    return reading
  }
}

const readers = new WeakMap<ScanEngine, FinishReader>()

/** One reader per engine (that is, per card edition), so images are read once per page load. */
export function finishReaderFor(engine: ScanEngine): FinishReader {
  let reader = readers.get(engine)
  if (!reader) {
    reader = new FinishReader(engine.index.cards)
    readers.set(engine, reader)
  }
  return reader
}
