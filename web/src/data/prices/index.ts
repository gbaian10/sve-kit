import { INDEX_KEY, PRICE_PREFIX } from "../../prices/paths"

export const PRICE_REQUEST_MS = 15_000

export async function readPriceFile(key: string, signal: AbortSignal): Promise<unknown> {
  const response = await fetch(PRICE_PREFIX + "/" + key, {
    cache: key === INDEX_KEY ? "no-cache" : "default",
    redirect: "error",
    signal: AbortSignal.any([signal, AbortSignal.timeout(PRICE_REQUEST_MS)]),
  })
  if (!response.ok) throw new Error("Price data unavailable")
  return response.json()
}
