import type { SharedDeck } from "../accounts"
import { MAX_COPIES, MAX_ROWS } from "../decklog"
import { parseDeckContent } from "./parse"
import type { DeckBasis, DeckEntry, DeckLeader } from "./types"

const MAX_NAME_LENGTH = 50
const INVISIBLE = /[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}\p{Cs}\p{Zl}\p{Zp}]/gu
// Registry IDs have a fixed width. Basis codes use the snapshot's Code alphabet.
const CARD_ID = /^c:[0-9a-f]{32}$/u
const PRINTING_ID = /^p:[0-9a-f]{32}$/u
const BASIS_CODE = /^[a-z][a-z0-9_-]{0,31}$/u

export function validCloudDeckName(name: string): boolean {
  return (
    name.trim() !== "" &&
    Array.from(name).length <= MAX_NAME_LENGTH &&
    name.replace(INVISIBLE, "") === name
  )
}

function boundedName(name: string, limit = MAX_NAME_LENGTH): string {
  return Array.from(name.replace(INVISIBLE, "").trim()).slice(0, limit).join("").trimEnd()
}

export function cloudCopyName(name: string, suffix: string): string {
  return `${boundedName(name, MAX_NAME_LENGTH - Array.from(suffix).length)}${suffix}`.trim()
}

function validBasis(basis: DeckBasis): boolean {
  return BASIS_CODE.test(basis.kind === "class" ? basis.classCode : basis.titleCode)
}

function validCard({ cardId, printingId }: DeckLeader): boolean {
  return CARD_ID.test(cardId) && (printingId === undefined || PRINTING_ID.test(printingId))
}

export function withinDeckLimits(deck: SharedDeck): boolean {
  return (
    validCloudDeckName(deck.name) &&
    validBasis(deck.basis) &&
    (deck.leader === null || validCard(deck.leader)) &&
    [deck.main, deck.evolve, deck.side].every(
      (rows) =>
        rows.length <= MAX_ROWS && rows.every((row) => row.count <= MAX_COPIES && validCard(row)),
    )
  )
}

function safeCard(card: DeckLeader): DeckLeader | null {
  if (!CARD_ID.test(card.cardId)) return null
  return validCard(card) ? card : { cardId: card.cardId }
}

function safeRows(rows: readonly DeckEntry[]): DeckEntry[] {
  return rows.slice(0, MAX_ROWS).flatMap((row) => {
    const card = safeCard(row)
    return card ? [{ ...card, count: Math.min(row.count, MAX_COPIES) }] : []
  })
}

export function readSharedDeck(
  value: unknown,
  code: string,
): { deck: SharedDeck; adjusted: boolean } | null {
  const deck = parseDeckContent(value)
  if (deck === null) return null
  if (withinDeckLimits(deck)) return { deck, adjusted: false }
  // Existing short codes remain readable. Never pass oversized fields or guess registry IDs.
  return {
    deck: {
      ...deck,
      name: boundedName(deck.name) || code,
      basis: validBasis(deck.basis) ? deck.basis : { kind: "class", classCode: "neutral" },
      leader: deck.leader && safeCard(deck.leader),
      main: safeRows(deck.main),
      evolve: safeRows(deck.evolve),
      side: safeRows(deck.side),
    },
    adjusted: true,
  }
}
