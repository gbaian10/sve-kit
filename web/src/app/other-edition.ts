import { useEffect, useState } from "react"

import { catalogOf, type LoadedSnapshot, type SnapshotClient } from "../data"
import type { Region } from "../domain/search"

type Comparison =
  | { readonly phase: "pending"; readonly signal: AbortSignal }
  | { readonly phase: "ready"; readonly snapshot: LoadedSnapshot }
  | { readonly phase: "error" }

export function useOtherEdition(
  client: SnapshotClient,
  edition: Region,
  enabled: boolean,
  ready: boolean,
  manifestHash?: string,
) {
  const [attempt, setAttempt] = useState(0)
  const [result, setResult] = useState<{
    client: SnapshotClient
    key: string
    attempt: number
    state: Comparison
  }>()
  const key = `${manifestHash ?? ""}/${edition}`
  const last = result?.client === client && result.key === key ? result : undefined
  const state = last?.attempt === attempt ? last.state : undefined
  // Background rechecks toggle readiness; a finished comparison must not be requested again.
  const loaded = state?.phase === "ready"
  useEffect(() => {
    const loadCatalog = client.catalog
    if (!enabled || !ready || loaded || !loadCatalog) return
    const abort = new AbortController()
    const { signal } = abort
    const publish = (state: Comparison) => {
      if (!signal.aborted) setResult({ client, key, attempt, state })
    }
    // A catalog already in memory can settle before there is anything to announce.
    const timer = setTimeout(() => {
      publish({ phase: "pending", signal })
    }, 0)
    void (async () => {
      try {
        const snapshot = await loadCatalog(edition === "jp" ? "en" : "jp", signal)
        publish({ phase: "ready", snapshot })
      } catch {
        publish({ phase: "error" })
      } finally {
        clearTimeout(timer)
      }
    })()
    return () => {
      abort.abort()
      clearTimeout(timer)
    }
  }, [client, edition, enabled, ready, loaded, key, attempt])
  const current =
    enabled && (loaded || ready) && (state?.phase !== "pending" || !state.signal.aborted)
      ? state
      : undefined
  const snapshot = current?.phase === "ready" ? current.snapshot : undefined
  const retrying = enabled && ready && last?.state.phase === "error" && last.attempt !== attempt
  return {
    phase: current?.phase ?? (retrying ? "pending" : "idle"),
    snapshot,
    catalog: snapshot ? catalogOf(snapshot) : undefined,
    retry: () => {
      setAttempt((value) => value + 1)
    },
  }
}
