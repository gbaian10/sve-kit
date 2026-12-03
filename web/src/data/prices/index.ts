import { INDEX_KEY, PRICE_PREFIX } from "../../prices/paths"

export const PRICE_REQUEST_MS = 15_000

export interface ClockReading {
  readonly wall: number
  readonly monotonic: number
}

export function readClock(): ClockReading {
  return { wall: Date.now(), monotonic: performance.now() }
}

export function elapsedSince(start: ClockReading): number {
  // Wall time includes sleep, while monotonic time survives wall-clock corrections.
  return Math.max(Date.now() - start.wall, performance.now() - start.monotonic)
}

export async function readPriceFile<T>(
  key: string,
  signal: AbortSignal,
  decode: (value: unknown) => T,
  revalidate = false,
): Promise<T> {
  const startedAt = readClock()
  const requestSignal = AbortSignal.any([signal, AbortSignal.timeout(PRICE_REQUEST_MS)])
  const response = await fetch(PRICE_PREFIX + "/" + key, {
    cache: key === INDEX_KEY || revalidate ? "no-cache" : "default",
    redirect: "error",
    signal: requestSignal,
  })
  if (!response.ok) throw new Error("Price data unavailable")
  const value = decode(await response.json())
  requestSignal.throwIfAborted()
  // AbortSignal.timeout stops counting while the page is frozen.
  if (elapsedSince(startedAt) >= PRICE_REQUEST_MS) throw new Error("Late price file")
  return value
}
