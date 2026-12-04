import { type Row, stringValue } from "../../data"
import { PROMO_RARITY, RARITY_LADDER } from "../../domain/representative"
import type { Region } from "../../domain/search"

// A bare premium has no rarity code, so it and the other uncoded printings get sort keys of their own.
const RARITY_ORDER: readonly string[] = ["unknown", ...RARITY_LADDER, "premium", PROMO_RARITY]
const rank = (row: Row): number => {
  const code = row["rarity_code"]
  const key = typeof code === "string" ? code : row["premium"] === true ? "premium" : "unknown"
  const index = RARITY_ORDER.indexOf(key)
  return index < 0 ? RARITY_ORDER.indexOf("unknown") : index
}

const specialNumber = (row: Row): boolean =>
  !/^(?:T|LD)?\d/u.test(stringValue(row["card_no"]).split("-")[1] ?? "")

function compareUnnumbered(a: Row, b: Row): number {
  const dateA = stringValue(a["manual_available_on"] ?? "")
  const dateB = stringValue(b["manual_available_on"] ?? "")
  return (
    Number(dateA === "") - Number(dateB === "") ||
    dateA.localeCompare(dateB, "en") ||
    stringValue(a["printed_code"] ?? "").localeCompare(stringValue(b["printed_code"] ?? ""), "en", {
      numeric: true,
    })
  )
}

export function printingGroups(rows: readonly Row[]): { region: Region; printings: Row[] }[] {
  return (["jp", "en"] as const)
    .map((region) => ({
      region,
      printings: rows
        .filter((row) => row["region"] === region)
        .sort(
          (a, b) =>
            rank(a) - rank(b) ||
            Number(a["premium"] === true) - Number(b["premium"] === true) ||
            Number(specialNumber(a)) - Number(specialNumber(b)) ||
            stringValue(a["card_no"]).localeCompare(stringValue(b["card_no"]), "en", {
              numeric: true,
            }) ||
            (a["card_no"] === "" && b["card_no"] === "" ? compareUnnumbered(a, b) : 0) ||
            stringValue(a["id"]).localeCompare(stringValue(b["id"]), "en"),
        ),
    }))
    .filter((group) => group.printings.length > 0)
}
