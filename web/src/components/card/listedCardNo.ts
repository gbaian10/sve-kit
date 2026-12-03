import type { CardSummary } from "../../data"

/** Use the code printed on the card face when the printing has no card number. */
export function listedCardNo(printing: Pick<CardSummary, "cardNo" | "printedCode">): string {
  return printing.cardNo || printing.printedCode || ""
}
