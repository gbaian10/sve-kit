// @vitest-environment-options {"url":"https://dev.svekit.app"}
import "fake-indexeddb/auto"

import { afterEach, expect, it, vi } from "vitest"

import { createDeck, renameDeck } from "../domain/deck/model"
import { createI18n } from "../i18n"
import { deckSaveMessage, decksStore } from "./decks"
import { readDecks, writeDeck } from "./decks-db"

const title = (name: string) =>
  createDeck(
    { name, edition: "jp", format: "standard", basis: { kind: "class", classCode: "neutral" } },
    new Date(),
  )

afterEach(() => {
  vi.unstubAllGlobals()
})

it("moves local decks only after confirmation and preserves queued edits after a conflict", async () => {
  const oversized = { ...title("🃏".repeat(51)), id: "0" }
  await writeDeck(oversized)
  const local = title("Local deck")
  await writeDeck(local)
  let cloud = { deck: local, version: crypto.randomUUID() }
  let imported = false
  let uploads = 0
  let writeCalls = 0
  let authorized = true
  let reply: ((response: Response) => void) | undefined
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    if (url === "/api/account") {
      return Promise.resolve(
        Response.json({
          account: {
            id: "synthetic-account",
            nickname: "Player 4821",
            identities: [{ provider: "google", name: "Player", email: null }],
          },
          providers: ["google"],
        }),
      )
    }
    if (url === "/api/account/decks/import") {
      uploads += 1
      if (uploads === 1) return Promise.resolve(new Response(null, { status: 503 }))
      imported = true
      return Promise.resolve(Response.json({ id: local.id }))
    }
    if (url === "/api/account/decks")
      return Promise.resolve(
        authorized ? Response.json(imported ? [cloud] : []) : new Response(null, { status: 401 }),
      )
    if (init?.method === "PUT") {
      writeCalls += 1
      return new Promise<Response>((resolve) => {
        reply = resolve
      })
    }
    throw new Error(`Unexpected endpoint: ${url}`)
  })
  const unsubscribe = decksStore.subscribe(() => undefined)
  try {
    await vi.waitFor(() => {
      expect(decksStore.get().cloud?.status).toBe("import-error")
    })
    expect(await readDecks()).toEqual([oversized, local])
    await decksStore.retrySync()
    expect(await readDecks()).toEqual([oversized])
    expect(decksStore.get().cloud?.status).toBe("import-skipped")
    expect(uploads).toBe(2)

    const limitError = await decksStore.save(oversized).then(
      () => undefined,
      (error: unknown) => error,
    )
    expect(limitError).toEqual(new Error("Deck exceeds cloud limits"))
    expect(writeCalls).toBe(0)
    const i18n = await createI18n("en")
    expect(deckSaveMessage(i18n.t, limitError)).toMatch(/^This deck exceeds cloud limits\./u)
    expect(deckSaveMessage(i18n.getFixedT("ja"), limitError)).toMatch(
      /^クラウドの制限を超えています/u,
    )
    expect(deckSaveMessage(i18n.t, new Error("offline"))).toBe("The deck was not saved. Try again.")
    expect(decksStore.get().cloud?.drafts).toEqual([])
    const original = decksStore.get()
    if (original.status !== "ready" || original.decks[0] === undefined)
      throw new Error("Deck missing")

    const first = renameDeck(original.decks[0], "First local edit", new Date())
    const firstWrite = decksStore.save(first, original.decks[0])
    void firstWrite.catch(() => undefined)
    const second = renameDeck(first, "Second local edit", new Date())
    const secondWrite = decksStore.save(second, first)
    void secondWrite.catch(() => undefined)
    await vi.waitFor(() => {
      expect(reply).toBeDefined()
    })
    cloud = { deck: renameDeck(local, "Other device", new Date()), version: crypto.randomUUID() }
    reply?.(new Response(null, { status: 409 }))
    await expect(firstWrite).rejects.toThrow()
    await expect(secondWrite).rejects.toThrow()
    await vi.waitFor(() => {
      expect(decksStore.get()).toMatchObject({
        status: "ready",
        decks: [cloud.deck],
        cloud: { status: "conflict", drafts: [second] },
      })
    })
    expect(writeCalls).toBe(1)
    authorized = false
    await decksStore.reload()
    expect(decksStore.get()).toMatchObject({
      status: "unavailable",
      cloud: { status: "session-expired", drafts: [second] },
    })
    authorized = true
    await decksStore.reload()
    expect(decksStore.get()).toMatchObject({
      status: "ready",
      decks: [cloud.deck],
      cloud: { drafts: [second] },
    })
    expect(await readDecks()).toEqual([oversized])
  } finally {
    unsubscribe()
  }
})
