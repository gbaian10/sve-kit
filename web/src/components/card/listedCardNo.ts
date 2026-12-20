import type { CardSummary } from "../../data"
import { nonEmpty } from "../../domain/non-empty"

/** Use the code printed on the card face when the printing has no card number. */
export function listedCardNo(printing: Pick<CardSummary, "cardNo" | "printedCode">): string {
  return nonEmpty(printing.cardNo) ?? printing.printedCode ?? ""
}
