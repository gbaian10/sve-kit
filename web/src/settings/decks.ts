import type { TFunction } from "i18next"
import { useSyncExternalStore } from "react"

import { AccountRequestError, cloudDeckApi } from "../data"
import { withinDeckLimits } from "../domain/deck/share"
import type { Deck } from "../domain/deck/types"
import { accountSession, hadCloudSession } from "./account-api"
import { deleteDeck, readDecks, removeImportedDeck, writeDeck } from "./decks-db"

type ImportStatus = "ready" | "importing" | "import-error" | "import-full" | "import-skipped"

export interface DeckSync {
  status: ImportStatus | "saving" | "error" | "conflict" | "session-expired"
  drafts: readonly Deck[]
}

export type DecksState =
  | { readonly status: "loading" | "unavailable"; readonly cloud?: DeckSync }
  | { readonly status: "ready"; readonly decks: readonly Deck[]; readonly cloud?: DeckSync }

const CHANNEL = "sve-kit-decks"
type Change = (decks: readonly Deck[]) => readonly Deck[]
type Version = { token: string | null }
class CloudDeckLimitError extends Error {}

export function deckSaveMessage(t: TFunction, error: unknown): string {
  return error instanceof CloudDeckLimitError ? t("decks.cloud.limits") : t("decks.saveFailed")
}

const newestFirst = (a: Deck, b: Deck) =>
  b.updatedAt.localeCompare(a.updatedAt) || a.id.localeCompare(b.id)

function createDecksStore() {
  let state: DecksState = { status: "loading" }
  let loading: Promise<void> | undefined
  let channel: BroadcastChannel | undefined
  let account: string | null = null
  let syncing: Promise<void> | undefined
  let confirmed: readonly Deck[] = []
  let writes: Promise<void> = Promise.resolve()
  let generation = 0
  let transportError = false
  let cloudLoaded = false
  let sessionExpired = false
  let importStatus: ImportStatus = "ready"
  let conflict = false
  const pending: Change[] = []
  const versions = new WeakMap<Deck, Version>()
  const drafts = new Map<string, Deck>()
  const listeners = new Set<() => void>()

  const publish = (next: DecksState) => {
    state = next
    for (const listener of listeners) listener()
  }
  const show = () => {
    const decks = pending.reduce<readonly Deck[]>((list, change) => change(list), confirmed)
    const sorted = decks.toSorted(newestFirst)
    if (account === null) {
      publish({ status: "ready", decks: sorted })
      return
    }
    const status = sessionExpired
      ? "session-expired"
      : pending.length > 0
        ? "saving"
        : conflict
          ? "conflict"
          : transportError
            ? "error"
            : importStatus
    const cloud = { status, drafts: Array.from(drafts.values()) } satisfies DeckSync
    publish(
      cloudLoaded ? { status: "ready", decks: sorted, cloud } : { status: "unavailable", cloud },
    )
  }
  const refreshLocal = async () => {
    try {
      confirmed = await readDecks()
      show()
    } catch {
      publish({ status: "unavailable" })
    }
  }
  const refreshCloud = async (id: string): Promise<void> => {
    if (pending.length > 0) return
    const before = generation
    try {
      const rows = await cloudDeckApi.list(id)
      if (before !== generation) {
        // A write landed meantime and its follow-up refresh joined this one, so read again.
        if (pending.length === 0) await refreshCloud(id)
        return
      }
      confirmed = rows.map(({ deck, version }) => {
        versions.set(deck, { token: version })
        const draft = drafts.get(deck.id)
        if (draft !== undefined && JSON.stringify(draft) === JSON.stringify(deck))
          drafts.delete(deck.id)
        return deck
      })
      cloudLoaded = true
      sessionExpired = false
      transportError = false
      show()
    } catch (error) {
      if (before !== generation) {
        if (pending.length === 0) await refreshCloud(id)
        return
      }
      transportError = true
      if (error instanceof AccountRequestError && error.status === 401) {
        // Keep drafts in the tab while requiring the same account to sign in again.
        confirmed = []
        cloudLoaded = false
        sessionExpired = true
        if (drafts.size === 0) window.location.reload()
      }
      show()
    }
  }
  const refresh = async () => {
    if (account === null) return refreshLocal()
    const id = account
    syncing ??= refreshCloud(id).finally(() => {
      syncing = undefined
    })
    return syncing
  }
  const migrate = async (id: string) => {
    const local = await readDecks().catch(() => [])
    if (local.length === 0) {
      importStatus = "ready"
      show()
      return
    }
    importStatus = "importing"
    show()
    let skipped = false
    try {
      for (const deck of local) {
        if (!withinDeckLimits(deck)) {
          skipped = true
          continue
        }
        try {
          await cloudDeckApi.import(id, deck)
        } catch (error) {
          if (!(error instanceof AccountRequestError && error.status === 400)) throw error
          skipped = true
          continue
        }
        await removeImportedDeck(deck)
      }
      channel?.postMessage("changed")
      importStatus = skipped ? "import-skipped" : "ready"
    } catch (error) {
      importStatus =
        error instanceof AccountRequestError && error.status === 422
          ? "import-full"
          : "import-error"
    }
    await refresh()
    show()
  }
  const load = () => {
    if (loading) return loading
    if (channel === undefined && typeof BroadcastChannel !== "undefined") {
      channel = new BroadcastChannel(CHANNEL)
      channel.onmessage = () => {
        void refresh()
      }
    }
    loading = accountSession()
      .catch(() => null)
      .then(async (session) => {
        if (session === null && hadCloudSession()) {
          publish({ status: "unavailable", cloud: { status: "error", drafts: [] } })
          return
        }
        account = session?.account?.id ?? null
        await refresh()
        if (account !== null && cloudLoaded) await migrate(account)
      })
    return loading
  }

  const write = async (
    change: Change,
    local: () => Promise<void>,
    cloud: (id: string) => Promise<unknown>,
    draft?: Deck,
  ) => {
    if (state.status === "loading") await load()
    if (state.status !== "ready") throw new Error("Decks are unavailable")
    const id = account
    const done = writes.then(() => (id === null ? local() : cloud(id)))
    writes = done.then(
      () => undefined,
      () => undefined,
    )
    generation += 1
    pending.push(change)
    show()
    try {
      await done
      confirmed = change(confirmed)
      channel?.postMessage("changed")
    } catch (error) {
      if (id !== null) {
        conflict ||= error instanceof AccountRequestError && error.status === 409
        transportError = true
        if (draft !== undefined) drafts.set(draft.id, draft)
      }
      throw error
    } finally {
      pending.splice(pending.indexOf(change), 1)
      show()
      if (id !== null && pending.length === 0 && transportError) void refresh()
    }
  }

  const send = async (deck: Deck, previous?: Deck) => {
    if (state.status === "loading") await load()
    if (account !== null && !withinDeckLimits(deck))
      throw new CloudDeckLimitError("Deck exceeds cloud limits")
    const result: Version = { token: null }
    versions.set(deck, result)
    const base = previous === undefined ? undefined : versions.get(previous)
    await write(
      (decks) => [...decks.filter((item) => item.id !== deck.id), deck],
      () => writeDeck(deck),
      async (id) => {
        const token = base?.token
        if (previous !== undefined && !token) throw new AccountRequestError(409)
        result.token = (await cloudDeckApi.save(id, deck, token ?? null)).version
      },
      deck,
    )
  }

  const visible = () => {
    if (document.visibilityState !== "visible") return
    if (account !== null) void refresh()
    else if (window.location.protocol === "https:" && hadCloudSession())
      void accountSession(true).then(
        ({ account: active }) => {
          if (active !== null) window.location.reload()
        },
        () => undefined,
      )
  }
  let timer: ReturnType<typeof setInterval> | undefined
  return {
    get: () => state,
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      void load().then(() => {
        if (listeners.size === 0 || timer !== undefined) return
        timer = setInterval(visible, 30000)
        window.addEventListener("focus", visible)
        document.addEventListener("visibilitychange", visible)
      })
      return () => {
        listeners.delete(listener)
        if (listeners.size !== 0) return
        clearInterval(timer)
        timer = undefined
        window.removeEventListener("focus", visible)
        document.removeEventListener("visibilitychange", visible)
      }
    },
    save: send,
    remove: (deck: Deck | string) => {
      const id = typeof deck === "string" ? deck : deck.id
      const base = typeof deck === "string" ? undefined : versions.get(deck)
      return write(
        (decks) => decks.filter((item) => item.id !== id),
        () => deleteDeck(id),
        async (owner) => {
          if (!base?.token) throw new AccountRequestError(409)
          await cloudDeckApi.remove(owner, id, base.token)
        },
      )
    },
    share: async (deck: Deck) => {
      const token = versions.get(deck)?.token
      if (account === null || !token)
        throw new Error("Cannot share a deck without a saved cloud version")
      return (await cloudDeckApi.share(account, deck.id, token)).code
    },
    clearDraft: (id: string) => {
      drafts.delete(id)
      if (drafts.size === 0) conflict = false
      show()
    },
    reload: refresh,
    retrySync: async () => {
      if (account === null) {
        loading = undefined
        await load()
      } else if (importStatus === "import-error" || importStatus === "import-full") {
        await migrate(account)
      } else {
        conflict = false
        const loaded = cloudLoaded
        await refresh()
        if (!loaded && cloudLoaded) await migrate(account)
      }
    },
  }
}

export const decksStore = createDecksStore()

export function useDecks(): DecksState {
  return useSyncExternalStore(decksStore.subscribe, decksStore.get, decksStore.get)
}
