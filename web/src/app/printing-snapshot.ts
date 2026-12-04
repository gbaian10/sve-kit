import {
  type Catalog,
  catalogOf,
  completePrintingSnapshot,
  type LoadedSnapshot,
  type SnapshotClient,
} from "../data"

/** The pinned client and the catalog that lists every printing of the given cards with its summary. */
export async function relatedPrintings(
  client: SnapshotClient,
  snapshot: LoadedSnapshot,
  cardIds: readonly string[],
  regions: readonly ("jp" | "en")[],
): Promise<{ readonly client: SnapshotClient; readonly catalog: Catalog }> {
  const supplemented = await completePrintingSnapshot(client, snapshot, cardIds, regions)
  return { client: { ...client, snapshot: () => supplemented }, catalog: catalogOf(supplemented) }
}
