import { readFile } from "node:fs/promises"

import {
  decodeIndex,
  decodeLatest,
  decodeShops,
  type LatestPrices,
  type PriceIndex,
  shopEntry,
  type Shops,
} from "../../../web/src/prices/data"
import { INDEX_KEY, PRICE_PREFIX } from "../../../web/src/prices/paths"
import { parseEnv } from "../env-file"

// The quotes are private: they are read, with a service credential, from a site that keeps
// them behind an access check. Which site and which credential are settings; neither is
// written here, and nothing here logs what it reads.

/** Where the quotes are read from. */
export interface PriceSource {
  /** The site's origin, without a trailing slash. */
  readonly origin: string
  /** A `KEY=value` file holding the id and the secret of a Cloudflare Access service token. */
  readonly accessFile: string
}

export interface PriceBook {
  readonly index: PriceIndex
  readonly shops: Shops
  readonly printings: LatestPrices["printings"]
}

type Failure = "credentials" | "access" | "missing" | "http" | "network" | "invalid"
export type PrivatePrices =
  { readonly book: PriceBook; readonly checkedAt: number } | { readonly failure: Failure }

class PriceError extends Error {
  readonly reason: Failure

  constructor(reason: Failure) {
    super(reason)
    this.reason = reason
  }
}

async function accessHeaders(file: string): Promise<Record<string, string>> {
  try {
    const env = [...parseEnv(await readFile(file, "utf8"))]
    const id = env.filter(([key]) => key.toUpperCase().includes("ID"))
    const secret = env.filter(([key]) => key.toUpperCase().includes("SECRET"))
    if (id.length === 1 && secret.length === 1 && id[0]?.[1] && secret[0]?.[1])
      return { "CF-Access-Client-Id": id[0][1], "CF-Access-Client-Secret": secret[0][1] }
  } catch {
    // Filesystem errors may include private paths.
  }
  throw new PriceError("credentials")
}

/** Reports how long a stage of loading took and, for a download, how many bytes it read. */
export type PriceTiming = (
  stage: "access" | "index" | "shops" | "latest",
  ms: number,
  bytes?: number,
) => void

export async function loadPrivatePrices(
  source: PriceSource,
  family: string | undefined,
  timing: PriceTiming = () => undefined,
): Promise<PrivatePrices> {
  try {
    const opened = performance.now()
    const headers = await accessHeaders(source.accessFile)
    timing("access", Math.round(performance.now() - opened))
    const get = async <T>(
      stage: "index" | "shops" | "latest",
      key: string,
      decode: (body: unknown) => T,
    ): Promise<T> => {
      let response: Response
      const signal = AbortSignal.timeout(15_000)
      const asked = performance.now()
      try {
        response = await fetch(`${source.origin}${PRICE_PREFIX}/${key}`, {
          headers: { ...headers, Accept: "application/json", "Cache-Control": "no-cache" },
          cache: "no-cache",
          redirect: "manual",
          signal,
        })
      } catch {
        throw new PriceError("network")
      }
      if (response.status === 404) throw new PriceError("missing")
      if (
        response.status === 401 ||
        response.status === 403 ||
        (response.status >= 300 && response.status < 400)
      )
        throw new PriceError("access")
      if (!response.ok) throw new PriceError("http")
      try {
        const body = await response.arrayBuffer()
        timing(stage, Math.round(performance.now() - asked), body.byteLength)
        return decode(JSON.parse(new TextDecoder().decode(body)))
      } catch {
        throw new PriceError(signal.aborted ? "network" : "invalid")
      }
    }
    const index = await get("index", INDEX_KEY, decodeIndex)
    const checkedAt = Date.now()
    const latest = family === undefined ? undefined : shopEntry(index.families, family)?.latest
    if (!family || !latest) return { book: { index, shops: {}, printings: {} }, checkedAt }
    const [shops, prices] = await Promise.all([
      get("shops", index.shops, decodeShops),
      get("latest", latest, (body) => decodeLatest(body, family)),
    ])
    return { book: { index, shops, printings: prices.printings }, checkedAt }
  } catch (error) {
    return { failure: error instanceof PriceError ? error.reason : "invalid" }
  }
}
