import { useEffect, useState } from "react"

import { cardPrintingSnapshot, catalogOf, type LoadedSnapshot, type SnapshotClient } from "../data"
import type { Region } from "../domain/search"
import { afterPaint } from "./snapshot"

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
  cardId?: string,
) {
  const [attempt, setAttempt] = useState(0)
  const [result, setResult] = useState<{
    client: SnapshotClient
    key: string
    attempt: number
    state: Comparison
  }>()
  const key = JSON.stringify([manifestHash, edition, cardId])
  // Preparing another printing pins a new client to the same card data.
  const sameCardData =
    cardId !== undefined &&
    manifestHash !== undefined &&
    result?.state.phase === "ready" &&
    result.client.base === client.base
  const last =
    result?.key === key && (result.client === client || sameCardData) ? result : undefined
  const state = last?.attempt === attempt ? last.state : undefined
  // Background rechecks toggle readiness; a finished comparison must not be requested again.
  const loaded = state?.phase === "ready"
  useEffect(() => {
    const loadCatalog = client.catalog
    const source = cardId === undefined ? undefined : client.snapshot()
    if (
      !enabled ||
      !ready ||
      loaded ||
      (cardId === undefined ? !loadCatalog : !source || !client.cardLocation)
    )
      return
    const abort = new AbortController()
    const { signal } = abort
    const publish = (state: Comparison) => {
      if (!signal.aborted) setResult({ client, key, attempt, state })
    }
    const start = async () => {
      const region = edition === "jp" ? "en" : "jp"
      // A catalog already in memory can settle before there is anything to announce.
      const timer = setTimeout(() => {
        publish({ phase: "pending", signal })
      }, 0)
      try {
        const snapshot =
          source && cardId !== undefined
            ? await cardPrintingSnapshot(client, source, cardId, region, signal)
            : await loadCatalog?.(region, signal)
        if (!snapshot) throw new Error("comparison snapshot unavailable")
        publish({ phase: "ready", snapshot })
      } catch {
        publish({ phase: "error" })
      } finally {
        clearTimeout(timer)
      }
    }
    const cancel =
      cardId === undefined
        ? undefined
        : afterPaint(() => {
            void start()
          })
    if (!cancel) void start()
    return () => {
      abort.abort()
      cancel?.()
    }
  }, [client, edition, enabled, ready, loaded, key, attempt, cardId])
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
