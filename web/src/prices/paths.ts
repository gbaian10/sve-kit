export const PRICE_PREFIX = "/prices-private"
export const INDEX_KEY = "v1/index.json"
export const FAMILY_CODE = /^[a-z0-9][a-z0-9_-]{0,31}$/
export const MONTH = /^20[0-9]{2}-(0[1-9]|1[0-2])$/
const LATEST_KEY = /^v1\/latest\/([a-z0-9][a-z0-9_-]{0,31})\.([0-9a-f]{64})\.json$/
const HISTORY_KEY =
  /^v1\/history\/([a-z0-9][a-z0-9_-]{0,31})\/(20[0-9]{2}-(?:0[1-9]|1[0-2]))\.([0-9a-f]{64})\.json$/
export const SHOPS_KEY = /^v1\/shops\.[0-9a-f]{64}\.json$/

export function latestKeyFits(key: string, family: string): boolean {
  return LATEST_KEY.exec(key)?.[1] === family
}

export function historyKeyFits(key: string, family: string, month: string): boolean {
  const match = HISTORY_KEY.exec(key)
  return match?.[1] === family && match[2] === month
}

export function pricePath(pathname: string): boolean {
  // Cloudflare may hand over an undecoded spelling; every variant must stay closed, not reach the SPA.
  pathname = pathname
    .replace(/%([2-7][0-9a-f])/gi, (_, hex: string) => String.fromCharCode(parseInt(hex, 16)))
    .replace(/\/{2,}/g, "/")
    .toLowerCase()
  return (
    pathname === PRICE_PREFIX ||
    pathname.startsWith(PRICE_PREFIX + "/") ||
    pathname.startsWith(PRICE_PREFIX + "%") ||
    pathname.startsWith(PRICE_PREFIX + "\\")
  )
}

export function priceKey(pathname: string): string | undefined {
  if (!pathname.startsWith(PRICE_PREFIX + "/")) return undefined
  const key = pathname.slice(PRICE_PREFIX.length + 1)
  if (/[^a-z0-9_./-]/.test(key)) return undefined
  return key === INDEX_KEY || LATEST_KEY.test(key) || HISTORY_KEY.test(key) || SHOPS_KEY.test(key)
    ? key
    : undefined
}

export function priceCacheControl(key: string): string {
  return key === INDEX_KEY
    ? "private, max-age=300, must-revalidate"
    : "private, max-age=86400, immutable"
}
