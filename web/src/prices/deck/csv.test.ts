import { describe, expect, it } from "vitest"

import type { Quote } from "./calc"
import { quoteCsv } from "./csv"

const card = {
  key: "c",
  name: "=SUM(A1), x",
  sections: ["main" as const],
  codeCopies: new Map([[1, 3]]),
  printings: [
    { intId: 1, cardNo: "X-1", rarity: "SL", rarityToken: "sl" },
    { intId: 2, cardNo: "X-2", rarity: "SR", rarityToken: "sr" },
  ],
}
const lot = {
  intId: 2,
  shop: "shop-a",
  price: 100,
  stock: 1,
  stockUnknown: false,
  stockAtLeast: true,
  listingId: 1,
  condition: "a",
  itemId: "9",
}

const quote: Quote = {
  cards: [
    {
      card,
      lines: [{ lot, copies: 1 }],
      copies: 3,
      missing: 2,
      blocked: 0,
      blockedFrom: [],
      replacedFrom: [1],
      unstockedPrintings: [],
      replaced: 1,
      noPrice: false,
      subtotal: 100,
    },
  ],
  total: 150,
  cardsTotal: 100,
  shippingTotal: 50,
  missingCopies: 2,
  blockedCopies: 0,
  replacedCopies: 1,
  shops: [{ shop: "shop-a", total: 100, copies: 1, shipping: 50 }],
  exact: true,
}

describe("quoteCsv", () => {
  it("writes lines, shortages, shipping and the total, safe for spreadsheets", () => {
    const excluded = {
      ...card,
      key: "excluded",
      name: "Excluded card",
      codeCopies: new Map([[1, 2]]),
    }
    const csv = quoteCsv(
      quote,
      {
        header: [
          "Section",
          "Card",
          "Card no.",
          "Rarity",
          "Shop",
          "Condition",
          "Price",
          "Qty",
          "Subtotal",
          "Note",
          "Link",
        ],
        section: () => "main",
        shopName: (id) => id.toUpperCase(),
        link: (item, cardNo) => "https://shop-a.example/" + String(item.itemId) + "?n=" + cardNo,
        missing: "short",
        noPrice: "none",
        blocked: "outside",
        replaced: (cardNos) => "was " + cardNos,
        stockAtLeast: "lower bound",
        stockUnknown: "unknown",
        shipping: "shipping",
        total: "total",
        incomplete: "incomplete",
      },
      { cards: [excluded, card], excludedNote: "out of total" },
    )
    expect(csv.split("\r\n")).toEqual([
      "Section,Card,Card no.,Rarity,Shop,Condition,Price,Qty,Subtotal,Note,Link",
      "main,Excluded card,X-1,,,,,2,,out of total,",
      `main,"'=SUM(A1), x",X-2,SR,SHOP-A,a,100,1,100,was X-1 / lower bound,https://shop-a.example/9?n=X-2`,
      `main,"'=SUM(A1), x",,,,,,2,,short,`,
      "shipping,,,,SHOP-A,,,,50,,",
      "total,,,,,,,,150,incomplete,",
      "",
    ])
  })
})
