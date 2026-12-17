import { parseDeck } from "../domain/deck/parse"
import type { Deck } from "../domain/deck/types"
import { objectStore } from "./idb"

/** Saved decks live in their own database so clearing caches never touches them. */
export const DECKS_DB_NAME = "sve-kit-decks"
const STORE = "decks"

const { open, transact } = objectStore(DECKS_DB_NAME, STORE, "deck", { keyPath: "id" })

/** Every stored deck that reads back whole; damaged records are left in place and skipped. */
export async function readDecks(): Promise<Deck[]> {
  const records = await transact("readonly", (store) => store.getAll() as IDBRequest<unknown[]>)
  return records.flatMap((record) => {
    const deck = parseDeck(record)
    return deck ? [deck] : []
  })
}

export async function writeDeck(deck: Deck): Promise<void> {
  await transact("readwrite", (store) => store.put(deck))
}

export async function deleteDeck(id: string): Promise<void> {
  await transact("readwrite", (store) => store.delete(id))
}

export async function removeImportedDeck(deck: Deck): Promise<void> {
  const database = await open()
  await new Promise<void>((resolve, reject) => {
    const transaction = database.transaction(STORE, "readwrite")
    const store = transaction.objectStore(STORE)
    const found = store.get(deck.id) as IDBRequest<unknown>
    found.onsuccess = () => {
      if (JSON.stringify(parseDeck(found.result)) === JSON.stringify(deck)) store.delete(deck.id)
    }
    transaction.oncomplete = () => {
      resolve()
    }
    transaction.onerror = transaction.onabort = () => {
      reject(transaction.error ?? new Error("Cannot remove migrated deck"))
    }
  })
}
