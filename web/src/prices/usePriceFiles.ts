import { useEffect, useState, useSyncExternalStore } from "react"

import { readPriceFile } from "../data/prices"

interface FileResult {
  readonly value?: unknown
  readonly failed?: true
}

function createPriceFiles() {
  let files: ReadonlyMap<string, FileResult> = new Map()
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
    select(keys: readonly string[], referenced: ReadonlySet<string>) {
      for (const [key, controller] of pending) {
        if (!keys.includes(key)) {
          pending.delete(key)
          controller.abort()
        }
      }

      const retained = new Map([...files].filter(([key]) => referenced.has(key)))
      if (retained.size !== files.size) {
        files = retained
        notify()
      }

      for (const key of keys) {
        if (pending.has(key) || files.has(key)) continue
        const controller = new AbortController()
        pending.set(key, controller)
        const finish = (result: FileResult) => {
          if (pending.get(key) !== controller) return
          pending.delete(key)
          files = new Map(files).set(key, result)
          notify()
        }
        void readPriceFile(key, controller.signal).then(
          (value) => {
            finish({ value })
          },
          () => {
            finish({ failed: true })
          },
        )
      }
    },
    clearPending() {
      for (const controller of pending.values()) controller.abort()
      pending.clear()
    },
    retry() {
      files = new Map([...files].filter(([, file]) => !file.failed))
      notify()
    },
  }
}

export function usePriceFiles(keys: readonly string[], referenced: readonly string[]) {
  const [store] = useState(createPriceFiles)
  const [attempt, retry] = useState(0)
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
    )
  }, [store, requestedKeys, referencedKeys, attempt])

  const files = useSyncExternalStore(store.subscribe, store.files, store.files)
  return {
    files,
    retry: () => {
      store.retry()
      retry((value) => value + 1)
    },
  }
}

export function resultOf<T>(
  files: ReadonlyMap<string, FileResult>,
  key: string | null | undefined,
  decode: (value: unknown) => T,
): { readonly value?: T; readonly failed?: true; readonly loading?: true } {
  if (key === null || key === undefined) return {}
  const file = files.get(key)
  if (file === undefined) return { loading: true }
  if (file.failed) return { failed: true }
  try {
    return { value: decode(file.value) }
  } catch {
    return { failed: true }
  }
}
