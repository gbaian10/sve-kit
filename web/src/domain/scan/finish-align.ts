import { createFinishFft, GRID } from "./finish-fft"
import type { Pixels } from "./geometry"

export const FINISH_WIDTH = 120
export const FINISH_HEIGHT = 168
const WIDTH = FINISH_WIDTH / 2
const HEIGHT = FINISH_HEIGHT / 2
const PAD = Math.floor(WIDTH * 0.12)
const SEARCH_WIDTH = WIDTH + 2 * PAD
const SEARCH_HEIGHT = HEIGHT + 2 * PAD
const ART_X = Math.floor(WIDTH * 0.12)
const ART_Y = Math.floor(HEIGHT * 0.1)
const ART_RIGHT = Math.floor(WIDTH * 0.88)
const ART_BOTTOM = Math.floor(HEIGHT * 0.6)
const SCALES = Array.from({ length: 11 }, (_, i) => 1 + (i - 5) * 0.03)

/** Reference-to-photo transform at 120 × 168, with the photo turned first if needed. */
export interface FinishAlignment {
  readonly scale: number
  readonly x: number
  readonly y: number
  readonly turned: boolean
}

// INTER_AREA uses a two-tap interpolation when the art template grows.
function enlargedAxis(input: number, output: number) {
  const ratio = output / input
  return Array.from({ length: output }, (_, at) => {
    const first = Math.floor(at * (1 / ratio))
    const fraction = Math.max(0, Math.fround(at + 1 - (first + 1) * ratio))
    return { first, second: Math.min(first + 1, input - 1), weight: fraction % 1 }
  })
}

function enlarge(
  data: ArrayLike<number>,
  width: number,
  height: number,
  outWidth: number,
  outHeight: number,
  out: Float32Array,
): void {
  const horizontal = enlargedAxis(width, outWidth)
  const vertical = enlargedAxis(height, outHeight)
  for (const [y, row] of vertical.entries())
    for (const [x, col] of horizontal.entries()) {
      const a = data[row.first * width + col.first] ?? 0
      const b = data[row.first * width + col.second] ?? 0
      const c = data[row.second * width + col.first] ?? 0
      const d = data[row.second * width + col.second] ?? 0
      const top = a * (1 - col.weight) + b * col.weight
      const bottom = c * (1 - col.weight) + d * col.weight
      out[y * outWidth + x] = top * (1 - row.weight) + bottom * row.weight
    }
}

function areaResize(
  data: ArrayLike<number>,
  width: number,
  height: number,
  outWidth: number,
  outHeight: number,
  channels: number,
  out: Float32Array | Uint8ClampedArray,
): void {
  if (out instanceof Float32Array && outWidth >= width && outHeight >= height) {
    enlarge(data, width, height, outWidth, outHeight, out)
    return
  }
  const scaleX = width / outWidth
  const scaleY = height / outHeight
  // OpenCV's dedicated 2× colour reduction rounds half up.
  const half = scaleX === 2 && scaleY === 2
  for (let y = 0; y < outHeight; y += 1) {
    const top = y * scaleY
    const bottom = (y + 1) * scaleY
    for (let x = 0; x < outWidth; x += 1) {
      const left = x * scaleX
      const right = (x + 1) * scaleX
      for (let c = 0; c < channels; c += 1) {
        let sum = 0
        for (let sy = Math.floor(top); sy < Math.ceil(bottom) && sy < height; sy += 1) {
          const wy = Math.min(bottom, sy + 1) - Math.max(top, sy)
          for (let sx = Math.floor(left); sx < Math.ceil(right) && sx < width; sx += 1) {
            const wx = Math.min(right, sx + 1) - Math.max(left, sx)
            sum += (data[(sy * width + sx) * channels + c] ?? 0) * wx * wy
          }
        }
        const value = sum / (scaleX * scaleY)
        out[(y * outWidth + x) * channels + c] = half ? Math.round(value) : value
      }
    }
  }
}

function resize(pixels: Pixels, width: number, height: number): Uint8ClampedArray {
  if (pixels.width === width && pixels.height === height) return pixels.data
  const data = new Uint8ClampedArray(width * height * 4)
  areaResize(pixels.data, pixels.width, pixels.height, width, height, 4, data)
  return data
}

const SIGMA = 1.5
const RADIUS = 6
const gaussian = Array.from({ length: 2 * RADIUS + 1 }, (_, i) =>
  Math.exp(-0.5 * ((i - RADIUS) / SIGMA) ** 2),
)
const gaussianSum = gaussian.reduce((sum, weight) => sum + weight, 0)
const kernel = gaussian.map((weight) => weight / gaussianSum)

// Mirror interior pixels at the card boundary, as in OpenCV's GaussianBlur.
function reflect(at: number, size: number): number {
  return Math.min(Math.abs(at), 2 * (size - 1) - at)
}

function blur(input: Float32Array): Float32Array {
  const rows = new Float32Array(input.length)
  const out = new Float32Array(input.length)
  for (let y = 0; y < HEIGHT; y += 1)
    for (let x = 0; x < WIDTH; x += 1) {
      let sum = 0
      for (let k = -RADIUS; k <= RADIUS; k += 1)
        sum += (input[y * WIDTH + reflect(x + k, WIDTH)] ?? 0) * (kernel[k + RADIUS] ?? 0)
      rows[y * WIDTH + x] = sum
    }
  for (let y = 0; y < HEIGHT; y += 1)
    for (let x = 0; x < WIDTH; x += 1) {
      let sum = 0
      for (let k = -RADIUS; k <= RADIUS; k += 1)
        sum += (rows[reflect(y + k, HEIGHT) * WIDTH + x] ?? 0) * (kernel[k + RADIUS] ?? 0)
      out[y * WIDTH + x] = sum
    }
  return out
}

export function normalizedArt(pixels: Pixels): Float32Array {
  const small = resize(pixels, WIDTH, HEIGHT)
  // Use the prototype's 8-bit grayscale conversion before local contrast normalisation.
  const gray = Float32Array.from(
    { length: WIDTH * HEIGHT },
    (_, i) =>
      (9798 * (small[4 * i] ?? 0) +
        19235 * (small[4 * i + 1] ?? 0) +
        3735 * (small[4 * i + 2] ?? 0) +
        16384) >>
      15,
  )
  const localMean = blur(gray)
  const detail = gray.map((g, i) => g - (localMean[i] ?? 0))
  const variance = blur(detail.map((v) => v * v))
  return detail.map((v, i) => v / Math.sqrt((variance[i] ?? 0) + 16))
}

// Valid template placements fit in this grid, so circular correlation cannot wrap at them.
const CELLS = GRID * GRID
const bitReverse = Array.from({ length: GRID }, (_, i) => {
  let reversed = 0
  for (let n = i, bits = GRID; bits > 1; bits >>= 1, n >>= 1) reversed = (reversed << 1) | (n & 1)
  return reversed
})
const cosines = Array.from({ length: GRID / 2 }, (_, i) => Math.cos((2 * Math.PI * i) / GRID))
const sines = Array.from({ length: GRID / 2 }, (_, i) => Math.sin((2 * Math.PI * i) / GRID))

function fftRow(real: Float32Array, imag: Float32Array, start: number, sign: number) {
  for (let i = 0; i < GRID; i += 1) {
    const j = bitReverse[i] ?? 0
    if (j <= i) continue
    const a = start + i
    const b = start + j
    const r = real[a] ?? 0
    const m = imag[a] ?? 0
    real[a] = real[b] ?? 0
    imag[a] = imag[b] ?? 0
    real[b] = r
    imag[b] = m
  }
  for (let half = 1; half < GRID; half *= 2) {
    for (let k = 0; k < half; k += 1) {
      const angle = (k * GRID) / (2 * half)
      const c = cosines[angle] ?? 0
      const s = (sines[angle] ?? 0) * sign
      for (let a = start + k; a < start + GRID; a += 2 * half) {
        const b = a + half
        const vr = real[b] ?? 0
        const vi = imag[b] ?? 0
        const r = c * vr - s * vi
        const m = c * vi + s * vr
        const ur = real[a] ?? 0
        const ui = imag[a] ?? 0
        real[a] = ur + r
        imag[a] = ui + m
        real[b] = ur - r
        imag[b] = ui - m
      }
    }
  }
}

function transpose(real: Float32Array, imag: Float32Array): void {
  for (let y = 1; y < GRID; y += 1)
    for (let x = 0; x < y; x += 1) {
      const a = y * GRID + x
      const b = x * GRID + y
      const r = real[a] ?? 0
      const m = imag[a] ?? 0
      real[a] = real[b] ?? 0
      imag[a] = imag[b] ?? 0
      real[b] = r
      imag[b] = m
    }
}

// Keep the frequency grid transposed, and skip rows outside the filled input or valid output.
function fftForward(real: Float32Array, imag: Float32Array, rows: number): void {
  for (let y = 0; y < rows; y += 1) fftRow(real, imag, y * GRID, -1)
  transpose(real, imag)
  for (let x = 0; x < GRID; x += 1) fftRow(real, imag, x * GRID, -1)
}

function fftInverse(real: Float32Array, imag: Float32Array, rows: number): void {
  for (let x = 0; x < GRID; x += 1) fftRow(real, imag, x * GRID, 1)
  transpose(real, imag)
  for (let y = 0; y < rows; y += 1) fftRow(real, imag, y * GRID, 1)
}

let simd: ReturnType<typeof createFinishFft> | undefined

const STRIDE = SEARCH_WIDTH + 1

function windowSum(table: Float64Array, x: number, y: number, width: number, height: number) {
  const a = y * STRIDE + x
  const b = a + height * STRIDE
  return (table[b + width] ?? 0) - (table[a + width] ?? 0) - (table[b] ?? 0) + (table[a] ?? 0)
}

function roundEven(value: number): number {
  const floor = Math.floor(value)
  return value - floor === 0.5 ? floor + (floor % 2) : Math.round(value)
}

export function locatePrintings(
  pixels: Pixels,
  references: readonly Float32Array[],
): FinishAlignment[] {
  const photo = normalizedArt(pixels)
  // Pack the upright and turned photos into the two components of one complex FFT.
  if (simd === undefined) simd = createFinishFft(bitReverse, cosines, sines)
  const real = simd?.real ?? new Float32Array(CELLS)
  const imag = simd?.imag ?? new Float32Array(CELLS)
  real.fill(0)
  imag.fill(0)
  // SIMD processes four contiguous columns at once, so start and end with image rows as columns.
  const stepX = simd ? GRID : 1
  const stepY = simd ? 1 : GRID
  const sums = new Float64Array(STRIDE * (SEARCH_HEIGHT + 1))
  const squares = new Float64Array(sums.length)
  for (let y = 0; y < SEARCH_HEIGHT; y += 1) {
    let sum = 0
    let square = 0
    for (let x = 0; x < SEARCH_WIDTH; x += 1) {
      const inside = x >= PAD && x < WIDTH + PAD && y >= PAD && y < HEIGHT + PAD
      const i = (y - PAD) * WIDTH + x - PAD
      const value = inside ? (photo[i] ?? 0) : 0
      real[y * stepY + x * stepX] = value
      imag[y * stepY + x * stepX] = inside ? (photo[photo.length - 1 - i] ?? 0) : 0
      sum += value
      square += value * value
      sums[(y + 1) * STRIDE + x + 1] = (sums[y * STRIDE + x + 1] ?? 0) + sum
      squares[(y + 1) * STRIDE + x + 1] = (squares[y * STRIDE + x + 1] ?? 0) + square
    }
  }
  if (simd) simd.forwardPhoto(SEARCH_HEIGHT)
  else fftForward(real, imag, SEARCH_HEIGHT)

  const corrReal = simd?.corrReal ?? new Float32Array(CELLS)
  const corrImag = simd?.corrImag ?? new Float32Array(CELLS)
  return references.map((reference) => {
    let bestScore = -2
    let best = { scale: 1, x: 0, y: 0, turned: false }
    for (const scale of SCALES) {
      const width = roundEven(WIDTH * scale)
      const height = roundEven(HEIGHT * scale)
      const scaled = new Float32Array(width * height)
      areaResize(reference, WIDTH, HEIGHT, width, height, 1, scaled)
      const left = roundEven(ART_X * scale)
      const top = roundEven(ART_Y * scale)
      const tw = roundEven(ART_RIGHT * scale) - left
      const th = roundEven(ART_BOTTOM * scale) - top
      const n = tw * th
      let sum = 0
      for (let y = 0; y < th; y += 1)
        for (let x = 0; x < tw; x += 1) sum += scaled[(top + y) * width + left + x] ?? 0
      const mean = sum / n
      let energy = 0
      corrReal.fill(0)
      corrImag.fill(0)
      for (let y = 0; y < th; y += 1)
        for (let x = 0; x < tw; x += 1) {
          const v = (scaled[(top + y) * width + left + x] ?? 0) - mean
          corrReal[y * stepY + x * stepX] = v
          energy += v * v
        }
      const maxX = SEARCH_WIDTH - tw
      const maxY = SEARCH_HEIGHT - th
      const flat = energy / n <= Number.EPSILON
      if (!flat) {
        // The inverse of photo × conjugate(template) yields both correlation maps.
        if (simd) simd.correlate(th, maxY + 1)
        else {
          fftForward(corrReal, corrImag, th)
          for (let i = 0; i < CELLS; i += 1) {
            const tr = corrReal[i] ?? 0
            const ti = corrImag[i] ?? 0
            const pr = real[i] ?? 0
            const pi = imag[i] ?? 0
            corrReal[i] = pr * tr + pi * ti
            corrImag[i] = pi * tr - pr * ti
          }
          fftInverse(corrReal, corrImag, maxY + 1)
        }
      }
      for (const turned of [false, true]) {
        const correlation = turned ? corrImag : corrReal
        for (let y = 0; y <= maxY; y += 1)
          for (let x = 0; x <= maxX; x += 1) {
            // The turned window has the same sums as the mirror of the upright window.
            const sx = turned ? maxX - x : x
            const sy = turned ? maxY - y : y
            const pSum = windowSum(sums, sx, sy, tw, th)
            const pEnergy = windowSum(squares, sx, sy, tw, th) - (pSum * pSum) / n
            const score = flat
              ? 1
              : pEnergy <= 0
                ? 0
                : Math.max(
                    -1,
                    Math.min(
                      1,
                      (correlation[y * stepY + x * stepX] ?? 0) /
                        (CELLS * Math.sqrt(energy * pEnergy)),
                    ),
                  )
            if (score > bestScore || (score === bestScore && best.turned && !turned)) {
              bestScore = score
              best = {
                scale,
                x: 2 * (x - PAD - ART_X * scale),
                y: 2 * (y - PAD - ART_Y * scale),
                turned,
              }
            }
          }
      }
    }
    return best
  })
}

export function alignedCrops(
  pixels: Pixels,
  alignments: readonly FinishAlignment[],
): Uint8ClampedArray[] {
  const source = resize(pixels, FINISH_WIDTH, FINISH_HEIGHT)
  // OpenCV's bilinear table rounds the sampling position to 1/32 pixel.
  return alignments.map(({ scale, x, y, turned }) => {
    const width = FINISH_WIDTH
    const height = FINISH_HEIGHT
    const out = new Uint8ClampedArray(width * height * 4)
    const origin = turned ? width * height - 1 : 0
    const direction = turned ? -1 : 1
    for (let dy = 0; dy < height; dy += 1) {
      const v = Math.max(0, Math.min(height - 1, Math.round((y + dy * scale) * 32) / 32))
      const y0 = Math.floor(v)
      const y1 = Math.min(y0 + 1, height - 1)
      const fy = v - y0
      for (let dx = 0; dx < width; dx += 1) {
        const u = Math.max(0, Math.min(width - 1, Math.round((x + dx * scale) * 32) / 32))
        const x0 = Math.floor(u)
        const x1 = Math.min(x0 + 1, width - 1)
        const fx = u - x0
        const topLeft = 4 * (origin + direction * (y0 * width + x0))
        const topRight = 4 * (origin + direction * (y0 * width + x1))
        const bottomLeft = 4 * (origin + direction * (y1 * width + x0))
        const bottomRight = 4 * (origin + direction * (y1 * width + x1))
        const output = 4 * (dy * width + dx)
        for (let c = 0; c < 3; c += 1) {
          const a = source[topLeft + c] ?? 0
          const b = source[topRight + c] ?? 0
          const d = source[bottomLeft + c] ?? 0
          const e = source[bottomRight + c] ?? 0
          const top = a + (b - a) * fx
          const bottom = d + (e - d) * fx
          out[output + c] = top + (bottom - top) * fy
        }
        out[output + 3] = 255
      }
    }
    return out
  })
}
