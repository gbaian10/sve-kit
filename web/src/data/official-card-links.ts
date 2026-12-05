import { officialCardUrl } from "../domain/cardRoute"
import { locateRegionalPrintings } from "./card-location"
import type { Catalog } from "./catalog"
import type { LoadedSnapshot, SnapshotClient } from "./client"
import type { Row } from "./format-v3/decode"
import { arrayValue, objectValue, stringValue } from "./format-v3/json"

export type OfficialCardLink = {
  readonly region: "jp" | "en"
  readonly url: string
}

function officialUrl(printing: Row | undefined, region: "jp" | "en"): string | undefined {
  if (printing?.["catalog_state"] !== "official") return undefined
  const cardNo = stringValue(printing["card_no"])
  if (!cardNo) return undefined
  return officialCardUrl(region, cardNo)
}

function preferredOfficial(card: Row | undefined, printings: readonly Row[], region: "jp" | "en") {
  const candidates = printings
    .filter((row) => row["region"] === region && row["catalog_state"] === "official")
    .sort((left, right) =>
      stringValue(left["card_no"]).localeCompare(stringValue(right["card_no"]), "en", {
        numeric: true,
      }),
    )
  const defaultId = arrayValue(card?.["regions"] ?? [])
    .map((view) => objectValue(view))
    .find((view) => view["region"] === region)?.["default_printing_id"]
  return candidates.find((row) => row["id"] === defaultId) ?? candidates[0]
}

export async function otherOfficialCardLink(
  client: SnapshotClient,
  source: LoadedSnapshot,
  cardId: string,
  selectedRegion: "jp" | "en",
  signal: AbortSignal,
): Promise<OfficialCardLink | undefined> {
  const region = selectedRegion === "jp" ? "en" : "jp"
  const { card, printings } = await locateRegionalPrintings(
    client,
    source,
    cardId,
    region,
    signal,
    "official",
  )
  const url = officialUrl(preferredOfficial(card, printings, region), region)
  return url ? { region, url } : undefined
}

/** Return official pages in the selected printing's region order, using its exact catalog number. */
export function officialCardLinks(
  catalog: Catalog,
  cardId: string,
  printingId: string,
  region: "jp" | "en",
): readonly OfficialCardLink[] {
  const printings = catalog.index.printingsOf(cardId)
  const current = catalog.index.printing(printingId)
  const orderedRegions = [region, region === "jp" ? "en" : "jp"] as const
  const links: OfficialCardLink[] = []
  for (const targetRegion of orderedRegions) {
    const selected =
      targetRegion === region && current?.["region"] === region
        ? current
        : preferredOfficial(catalog.index.card(cardId), printings, targetRegion)
    const url = officialUrl(selected, targetRegion)
    if (url) links.push({ region: targetRegion, url })
  }
  return links
}
