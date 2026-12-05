import {
  cardPrintingSnapshot,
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
  let supplemented: LoadedSnapshot
  if (snapshot.cardOnly) {
    const signal = new AbortController().signal
    const cards = await Promise.all(
      regions.flatMap((region) =>
        cardIds.map((id) => cardPrintingSnapshot(client, snapshot, id, region, signal)),
      ),
    )
    const present = new Set(snapshot.bootstrap.map((part) => part.identity))
    // Several targets can share a File; projected rows from that File are still per card.
    supplemented = {
      ...snapshot,
      bootstrap: [
        ...snapshot.bootstrap,
        ...cards.flatMap((card) => card.bootstrap.filter((part) => !present.has(part.identity))),
      ],
    }
  } else supplemented = await completePrintingSnapshot(client, snapshot, cardIds, regions)
  return { client: { ...client, snapshot: () => supplemented }, catalog: catalogOf(supplemented) }
}
