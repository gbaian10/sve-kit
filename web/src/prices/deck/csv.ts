import { copiesOf, type DeckPriceCard, type DeckPriceSection, type Lot, type Quote } from "./calc"

const CSV_SPECIAL = /[",\r\n]/

function csvCell(value: string | number): string {
  const text = String(value)
  // A leading formula character would run in a spreadsheet.
  const safe = /^[=+\-@\t\r]/.test(text) ? "'" + text : text
  return CSV_SPECIAL.test(safe) ? '"' + safe.replaceAll('"', '""') + '"' : safe
}

export interface CsvLabels {
  /** Eleven column names: section, card, card no., rarity, shop, condition, price, qty, subtotal, note, link. */
  readonly header: readonly string[]
  readonly section: (section: DeckPriceSection) => string
  readonly shopName: (shop: string) => string
  readonly link: (lot: Lot, cardNo: string) => string
  readonly missing: string
  readonly noPrice: string
  readonly blocked: string
  readonly replaced: (cardNos: string) => string
  readonly stockAtLeast: string
  readonly stockUnknown: string
  readonly shipping: string
  readonly total: string
  readonly incomplete: string
}

interface Row {
  readonly section?: string
  readonly card?: string
  readonly cardNo?: string
  readonly rarity?: string
  readonly shop?: string
  readonly condition?: string
  readonly price?: number
  readonly copies?: number
  readonly subtotal?: number
  readonly note?: string
  readonly link?: string
}

const COLUMNS = [
  "section",
  "card",
  "cardNo",
  "rarity",
  "shop",
  "condition",
  "price",
  "copies",
  "subtotal",
  "note",
  "link",
] as const

export function quoteCsv(
  quote: Quote,
  labels: CsvLabels,
  list?: { readonly cards: readonly DeckPriceCard[]; readonly excludedNote: string },
): string {
  const printingOf = (card: DeckPriceCard, intId: number) =>
    card.printings.find((printing) => printing.intId === intId)
  const rows: Row[] = []
  const quoted = new Map(quote.cards.map((row) => [row.card.key, row]))
  for (const card of list?.cards ?? quote.cards.map((row) => row.card)) {
    const section = card.sections.map(labels.section).join(" / ")
    const quoteRow = quoted.get(card.key)
    if (quoteRow === undefined) {
      rows.push({
        section,
        card: card.name,
        cardNo: [...card.codeCopies.keys()]
          .map((id) => printingOf(card, id)?.cardNo ?? "")
          .join(", "),
        copies: copiesOf(card),
        note: list?.excludedNote ?? "",
      })
      continue
    }
    const { lines, missing, noPrice, blocked, replacedFrom } = quoteRow
    const replaced = replacedFrom.length
      ? labels.replaced(replacedFrom.map((id) => printingOf(card, id)?.cardNo ?? "").join(", "))
      : ""
    for (const { lot, copies } of lines) {
      const printing = printingOf(card, lot.intId)
      const stock = lot.stockUnknown
        ? labels.stockUnknown
        : lot.stockAtLeast
          ? labels.stockAtLeast
          : ""
      rows.push({
        section,
        card: card.name,
        cardNo: printing?.cardNo ?? "",
        rarity: printing?.rarity ?? "",
        shop: labels.shopName(lot.shop),
        condition: lot.condition,
        price: lot.price,
        copies,
        subtotal: lot.price * copies,
        note: [replaced, stock].filter(Boolean).join(" / "),
        link: labels.link(lot, printing?.cardNo ?? ""),
      })
    }
    if (missing > 0)
      rows.push({
        section,
        card: card.name,
        copies: missing,
        note: blocked > 0 ? labels.blocked : noPrice ? labels.noPrice : labels.missing,
      })
  }
  for (const shop of quote.shops)
    if (shop.shipping > 0)
      rows.push({
        section: labels.shipping,
        shop: labels.shopName(shop.shop),
        subtotal: shop.shipping,
      })
  rows.push({
    section: labels.total,
    subtotal: quote.total,
    note: quote.missingCopies > 0 ? labels.incomplete : "",
  })
  return (
    [
      labels.header.map(csvCell).join(","),
      ...rows.map((row) => COLUMNS.map((column) => csvCell(row[column] ?? "")).join(",")),
    ].join("\r\n") + "\r\n"
  )
}
