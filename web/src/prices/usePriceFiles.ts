import { useEffect, useState, useSyncExternalStore } from "react"

import { readPriceFile } from "../data/prices"
import {
  decodeHistory,
  decodeLatest,
  decodeShops,
  type HistoryPrices,
  type LatestPrices,
  type PriceIndex,
  type Shops,
} from "./data"
import { priceShardScope } from "./paths"

interface DecodedFile {
  readonly latest?: LatestPrices
  readonly history?: HistoryPrices
  readonly shops?: Shops
}

interface FileResult extends DecodedFile {
  readonly failed?: true
}

function decodeFile(key: string, value: unknown): DecodedFile {
  const scope = priceShardScope(key)
  switch (scope.kind) {
    case "latest":
      return { latest: decodeLatest(value, scope.family) }
    case "history":
      return { history: decodeHistory(value, scope.family, scope.month) }
    case "shops":
      return { shops: decodeShops(value) }
  }
}

function createPriceFiles() {
  let files: ReadonlyMap<string, FileResult> = new Map()
  let retryFrom: PriceIndex | null | undefined
  const revalidate = new Set<string>()
  const pending = new Map<string, AbortController>()
  const listeners = new Set<() => void>()
  const notify = () => {
    for (const listener of listeners) listener()
  }

  return {
    files: () => files,
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    select(
      keys: readonly string[],
      referenced: ReadonlySet<string>,
      index: PriceIndex | undefined,
    ) {
      for (const [key, controller] of pending) {
        if (!keys.includes(key)) {
          pending.delete(key)
          controller.abort()
        }
      }

      // A retry can only use keys from the next successfully revalidated index.
      if (index === undefined || index === retryFrom) return
      const refreshed = retryFrom !== undefined
      const retained = new Map(
        [...files].filter(([key, file]) => {
          if (refreshed && file.failed) revalidate.add(key)
          return referenced.has(key) && !(refreshed && file.failed)
        }),
      )
      if (retained.size !== files.size) {
        files = retained
        notify()
      }
      retryFrom = undefined
      for (const key of revalidate) {
        if (!referenced.has(key)) revalidate.delete(key)
      }

      for (const key of keys) {
        if (pending.has(key) || files.has(key)) continue
        const controller = new AbortController()
        pending.set(key, controller)
        const finish = (result: FileResult) => {
          if (pending.get(key) !== controller) return
          pending.delete(key)
          revalidate.delete(key)
          files = new Map(files).set(key, result)
          notify()
        }
        void readPriceFile(
          key,
          controller.signal,
          (value) => decodeFile(key, value),
          revalidate.has(key),
        ).then(finish, () => {
          finish({ failed: true })
        })
      }
    },
    clearPending() {
      for (const controller of pending.values()) controller.abort()
      pending.clear()
    },
    retry(index: PriceIndex | undefined) {
      retryFrom = index ?? null
    },
  }
}

export function usePriceFiles(
  keys: readonly string[],
  referenced: readonly string[],
  { index, retry }: { readonly index: PriceIndex | undefined; readonly retry: () => void },
) {
  const [store] = useState(createPriceFiles)
  const requestedKeys = keys.join("\n")
  const referencedKeys = referenced.join("\n")

  useEffect(
    () => () => {
      store.clearPending()
    },
    [store],
  )
  useEffect(() => {
    store.select(
      requestedKeys === "" ? [] : requestedKeys.split("\n"),
      new Set(referencedKeys === "" ? [] : referencedKeys.split("\n")),
      index,
    )
  }, [store, requestedKeys, referencedKeys, index])

  const files = useSyncExternalStore(store.subscribe, store.files, store.files)
  return {
    files,
    retry: () => {
      store.retry(index)
      retry()
    },
  }
}

export function resultOf<Kind extends keyof DecodedFile>(
  files: ReadonlyMap<string, FileResult>,
  key: string | null | undefined,
  kind: Kind,
): { readonly value?: DecodedFile[Kind]; readonly failed?: true; readonly loading?: true } {
  if (key === null || key === undefined) return {}
  const file = files.get(key)
  if (file === undefined) return { loading: true }
  const value = file[kind]
  return value === undefined ? { failed: true } : { value }
}
