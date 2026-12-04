import { type CardRouteInput, locateCard } from "./card-route"
import { appendPrintings, type CardSummary, type Catalog, catalogOf, printingBase } from "./catalog"
import type { LoadedSnapshot, SnapshotClient } from "./client"
import { type Row } from "./format-v3/decode"
import { arrayValue, objectValue, stringValue } from "./format-v3/json"

/** Complete printing locators for the requested cards without rebuilding search membership. */
export async function completePrintingSnapshot(
  client: SnapshotClient,
  snapshot: LoadedSnapshot,
  cardIds: readonly string[],
  regions: readonly ("jp" | "en")[],
): Promise<LoadedSnapshot> {
  const base = await printingBase(snapshot, client.snapshot())
  const { index } = catalogOf(base)
  const owners = new Set(
    cardIds.flatMap((cardId) =>
      index
        .printingsOf(cardId)
        .filter((row) => regions.includes(row["region"] as "jp" | "en"))
        .map((row) => row["home_set_id"]),
    ),
  )
  const keys = [...base.files]
    .filter(
      ([, file]) =>
        file["purpose"] === "print" &&
        regions.includes(file["region"] as "jp" | "en") &&
        arrayValue(file["row_counts"]).some((raw) => {
          const row = arrayValue(raw)
          return row[0] === "printing" && owners.has(row[2])
        }),
    )
    .map(([key]) => key)
  const parts = (await Promise.all(keys.map((key) => client.fragments(key)))).flat()
  if (client.snapshot()?.manifestHash !== base.manifestHash) throw new Error("snapshot replaced")
  return appendPrintings(base, parts)
}

export async function cardPrintings(
  client: SnapshotClient,
  snapshot: LoadedSnapshot,
  cardId: string,
  regions: readonly ("jp" | "en")[] = [snapshot.region ?? "jp"],
): Promise<Catalog> {
  return catalogOf(await completePrintingSnapshot(client, snapshot, [cardId], regions))
}

/** Art identities are authored across regions; card numbers do not establish that relationship. */
function editionPrinting(source: Row, target: Catalog, region: "jp" | "en"): Row | undefined {
  const cardId = stringValue(source["card_id"])
  const candidates = target.index.printingsOf(cardId).filter((row) => row["region"] === region)
  const card = target.index.card(cardId)
  const defaultId = arrayValue(card?.["regions"] ?? [])
    .map((raw) => objectValue(raw))
    .find((view) => view["region"] === region)?.["default_printing_id"]
  const arts = new Set<unknown>(
    arrayValue(source["faces"] ?? [])
      .map((raw) => objectValue(raw)["art_id"])
      .filter((id) => typeof id === "string"),
  )
  const matches = candidates.filter((row) =>
    arrayValue(row["faces"] ?? []).some((raw) => arts.has(objectValue(raw)["art_id"])),
  )
  // printingsOf order follows fragment load order, so the fallback sorts to stay the same
  // whichever bands happen to be loaded.
  const preferred = (matches.length ? matches : candidates).toSorted(
    (a, b) =>
      stringValue(a["card_no"]).localeCompare(stringValue(b["card_no"]), "en", { numeric: true }) ||
      stringValue(a["id"]).localeCompare(stringValue(b["id"]), "en"),
  )
  return preferred.find((row) => row["id"] === defaultId) ?? preferred[0]
}

export async function locateEdition(
  client: SnapshotClient,
  input: CardRouteInput,
  region: "jp" | "en",
  signal: AbortSignal,
): Promise<CardSummary | undefined> {
  const source = await locateCard(client, input)
  signal.throwIfAborted()
  if (!client.catalog) throw new Error("catalog unavailable")
  const snapshot = await client.catalog(region, signal)
  const catalog = await cardPrintings(client, snapshot, source.printing.cardId)
  signal.throwIfAborted()
  const current = source.catalog.index.printing(source.printing.id)
  if (!current) throw new Error("source printing unavailable")
  const target = editionPrinting(current, catalog, region)
  if (!target) return undefined
  const summary = catalog.summary(stringValue(target["id"]))
  if (!summary) throw new Error("target printing unavailable")
  return summary
}
