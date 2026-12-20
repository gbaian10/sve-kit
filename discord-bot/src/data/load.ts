import { type Catalog, catalogOf } from "../../../web/src/data/catalog"
import type { Fetcher } from "../../../web/src/data/cdn"
import {
  createSnapshotClient,
  type LoadedSnapshot,
  type SnapshotClient,
} from "../../../web/src/data/client"
import type { Region } from "../../../web/src/domain/search"
import { buildRecords, type CardRecords, REGIONS } from "../search/records"

// web's snapshot client and catalog, run outside a browser. Imports name the modules directly:
// `web/src/data/index.ts` would pull in the scanner, the Service Worker and browser storage.

export interface RegionData {
  readonly region: Region
  readonly client: SnapshotClient
  readonly snapshot: LoadedSnapshot
  readonly catalog: Catalog
}

export interface PrintingRef {
  readonly region: Region
  readonly printingId: string
  readonly cardId: string
}

export interface CardData {
  readonly regions: Record<Region, RegionData>
  readonly records: CardRecords
  /** Printings by their permanent integer, the key controls carry. */
  readonly printingByIntId: ReadonlyMap<number, PrintingRef>
  readonly dataVersion: string
}

export interface LoadOptions {
  readonly fetch: Fetcher
  /** `index` reads the version index of a release root; `preview` a preview root's pointer. */
  readonly entry: "index" | "preview"
  /** Decoded detail files kept per region; lower it on a small host. */
  readonly detailCacheSize?: number
}

async function loadRegion(base: string, region: Region, options: LoadOptions): Promise<RegionData> {
  // One client per region: a second catalog through `client.catalog` comes without its printings.
  const client = createSnapshotClient(base, {
    fetch: options.fetch,
    entry: options.entry,
    region,
    // The gateway and CLI bundles do not ship a separate snapshot worker script.
    useWorker: false,
    ...(options.detailCacheSize !== undefined ? { detailCacheSize: options.detailCacheSize } : {}),
  })
  await client.load()
  const status = client.status()
  if (status.state === "error")
    throw new Error(`snapshot (${region}) failed to load: ${status.kind}: ${status.detail}`)
  await client.prefetchPrintings?.()
  const snapshot = client.snapshot()
  if (!snapshot) throw new Error(`snapshot (${region}) is not ready`)
  return { region, client, snapshot, catalog: catalogOf(snapshot) }
}

function isEvolved(data: RegionData, cardId: string): boolean {
  const { index } = data.catalog
  const front = index.facesOf(cardId)[0]
  const revision =
    typeof front?.["id"] === "string" ? index.displayRevision(front["id"], data.region) : undefined
  const kinds = revision?.["special_kinds"]
  return Array.isArray(kinds) && kinds.includes("evolve")
}

/** Both regions' catalogs and the merged search records built from them. */
export async function loadCardData(base: string, options: LoadOptions): Promise<CardData> {
  const [jp, en] = await Promise.all([
    loadRegion(base, "jp", options),
    loadRegion(base, "en", options),
  ])
  if (jp.snapshot.manifestHash !== en.snapshot.manifestHash)
    throw new Error("regional catalogs loaded different snapshot manifests")
  const regions: Record<Region, RegionData> = { jp, en }
  const records = buildRecords(
    REGIONS.map((region) => ({
      region,
      entries: regions[region].catalog.entries,
      sets: regions[region].catalog.sets,
      isEvolved: (cardId) => isEvolved(regions[region], cardId),
    })),
  )
  const printingByIntId = new Map<number, PrintingRef>()
  for (const region of REGIONS)
    for (const entry of regions[region].catalog.entries)
      for (const printing of entry.printings) {
        const intId = regions[region].catalog.summary(printing.id)?.intId
        if (intId !== undefined && printing.region === region)
          printingByIntId.set(intId, { region, printingId: printing.id, cardId: entry.cardId })
      }
  return { regions, records, printingByIntId, dataVersion: jp.snapshot.dataVersion }
}
