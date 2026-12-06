/**
 * Rebuild with `bunx -p wabt@1.0.39 wat2wasm finish-fft.wat -o finish-fft.wasm`.
 * Replace the embedded bytes with `base64 -w0 finish-fft.wasm`.
 */
const FINISH_FFT_WASM =
  "AGFzbQEAAAABLQdgAn9/AGAEe3t7ewJ7e2ABewF7YAJ7ewF7YAV/f397ewBgBH9/f3wAYAF/AAMJCAABAgMEBQYABQMBAAUHKAQDbWVtAgAHY29sdW1ucwAFCXRyYW5zcG9zZQAGCG11bHRpcGx5AAcK/wYIIAEBeyAA/QAEACECIAAgAf0ABAD9CwQAIAEgAv0LBAALJAAgACAC/fIBIAEgA/3yAf3xASABIAL98gEgACAD/fIB/fABCxoAIAAgAP0NCAkKCwwNDg8ICQoLDA0OD/1fCxwAIAD9XiAB/V79DQABAgMEBQYHEBESExQVFhcL/gECAn8IeyAAQYCABGohBSABQYCABGohBiAA/QAEACEHIAX9AAQAIQggAf0ABAAhCSAG/QAEACEKIAIEQCAAIAcgCf3kAf0LBAAgBSAIIAr95AH9CwQAIAEgByAJ/eUB/QsEACAGIAggCv3lAf0LBAAPCyAJ/V8gCv1fIAMgBBABIQwhCyAJEAIgChACIAMgBBABIQ4hDSAAIAf9XyAL/fABIAcQAiAN/fABEAP9CwQAIAUgCP1fIAz98AEgCBACIA798AEQA/0LBAAgASAH/V8gC/3xASAHEAIgDf3xARAD/QsEACAGIAj9XyAM/fEBIAgQAiAO/fEBEAP9CwQAC6oCAgl/AnsgAkECdCEJQQEhBANAIAEgBEEBdGovAQAhBSAFIARLBEAgACAEQQl0aiEGIAAgBUEJdGohB0EAIQgDQCAGIAhqIAcgCGoQACAGIAhqQYCABGogByAIakGAgARqEAAgCEEQaiEIIAggCUkNAAsLIARBAWohBCAEQYABSQ0AC0EBIQoDQEEAIQsDQCALQQl0IApuIQwgASAMaisDgAL9FCENIAMgASAMaisDgAai/RQhDiALIQQDQCAAIARBCXRqIQYgBiAKQQl0aiEHQQAhCANAIAYgCGogByAIaiALRSANIA4QBCAIQRBqIQggCCAJSQ0ACyAEIApBAXRqIQQgBEGAAUkNAAsgC0EBaiELIAsgCkkNAAsgCkEBdCEKIApBgAFJDQALC2EBBX9BBCEBA0BBACECA0AgACABQQd0aiACaiEDIAAgAkEHdGogAWohBCADKAIAIQUgAyAEKAIANgIAIAQgBTYCACACQQRqIQIgAiABSQ0ACyABQQRqIQEgAUGABEkNAAsLcQICfwJ7IAFBgIAEaiECA0AgAUGAgARqIQMgAP1dAwD9XyAA/V0DgIAE/V8gAf1dAwD9XyAD/V0DAP1f/e0BEAEhBSEEIAEgBP1e/VsDAAAgAyAF/V79WwMAACAAQQhqIQAgAUEIaiEBIAEgAkkNAAsL"

// Valid template placements fit in this grid, so circular correlation cannot wrap at them.
export const GRID = 128
const CELLS = GRID * GRID
const GRID_BYTES = CELLS * Float32Array.BYTES_PER_ELEMENT

interface Exports {
  readonly columns: (grid: number, tables: number, columns: number, sign: number) => void
  readonly transpose: (grid: number) => void
  readonly multiply: (photo: number, template: number) => void
}

interface FinishFft {
  readonly real: Float32Array
  readonly imag: Float32Array
  readonly corrReal: Float32Array
  readonly corrImag: Float32Array
  forwardPhoto(rows: number): void
  correlate(templateRows: number, outputRows: number): void
}

export function createFinishFft(
  bitReverse: readonly number[],
  cosines: readonly number[],
  sines: readonly number[],
): FinishFft | null {
  if (typeof WebAssembly === "undefined") return null
  const bytes = Uint8Array.from(atob(FINISH_FFT_WASM), (c) => c.charCodeAt(0))
  if (!WebAssembly.validate(bytes)) return null
  const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
  const mem = instance["mem"]
  if (
    !(mem instanceof WebAssembly.Memory) ||
    typeof instance["columns"] !== "function" ||
    typeof instance["transpose"] !== "function" ||
    typeof instance["multiply"] !== "function"
  )
    return null
  const columns = instance["columns"] as Exports["columns"]
  const transpose = instance["transpose"] as Exports["transpose"]
  const multiply = instance["multiply"] as Exports["multiply"]
  const photo = 0
  const template = 2 * GRID_BYTES
  const tables = 4 * GRID_BYTES
  const cosineOffset = tables + GRID * Uint16Array.BYTES_PER_ELEMENT
  const sineOffset = cosineOffset + (GRID / 2) * Float64Array.BYTES_PER_ELEMENT
  const buffer = mem.buffer
  new Uint16Array(buffer, tables, GRID).set(bitReverse)
  new Float64Array(buffer, cosineOffset, GRID / 2).set(cosines)
  new Float64Array(buffer, sineOffset, GRID / 2).set(sines)

  function transposePair(grid: number): void {
    transpose(grid)
    transpose(grid + GRID_BYTES)
  }

  // Putting each image row in a grid column lets the FFT process four image rows together.
  function forward(grid: number, rows: number): void {
    columns(grid, tables, rows, -1)
    transposePair(grid)
    columns(grid, tables, GRID, -1)
  }

  return {
    real: new Float32Array(buffer, photo, CELLS),
    imag: new Float32Array(buffer, photo + GRID_BYTES, CELLS),
    corrReal: new Float32Array(buffer, template, CELLS),
    corrImag: new Float32Array(buffer, template + GRID_BYTES, CELLS),
    forwardPhoto(rows) {
      forward(photo, rows)
    },
    correlate(templateRows, outputRows) {
      forward(template, templateRows)
      multiply(photo, template)
      columns(template, tables, GRID, 1)
      transposePair(template)
      columns(template, tables, outputRows, 1)
    },
  }
}
