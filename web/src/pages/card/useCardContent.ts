import { useCallback, useEffect, useRef, useState } from "react"

import {
  type CardContent,
  cardContentKey,
  pinCardClient,
  prepareCardContent,
} from "../../app/card-content"
import { prefetchCards, type PrefetchTarget, summaryRoute } from "../../app/card-prefetch"
import type { CardEntryState } from "../../app/listEntryState"
import { useCardSnapshot } from "../../app/snapshot"
import { useTextLanguage } from "../../components/card/text-language"
import { type CardRouteInput, locateCard, type LocatedCard, type SnapshotClient } from "../../data"
import type { Region } from "../../domain/search"
import type { CardViewProps } from "./CardPage"

// Each prepared card keeps its own catalog and text closure (several MB), so only nearby cards stay.
const PREPARED_CARDS = 4
// Route unmounts discard nearby cards; keep only the last ready card for a cached return.
const lastPrepared = new WeakMap<SnapshotClient, { key: string; value: CardContent }>()

/** The route hint a list or link handed over, as the card route input wants it. */
export function routeInput(
  namespace: CardRouteInput["namespace"],
  key: string,
  edition: Region,
  route: CardEntryState["route"] | undefined,
): CardRouteInput {
  return {
    namespace,
    key,
    edition,
    ...(route ? { hint: { ...route, id: route.printingId } } : {}),
  }
}

/**
 * Locates and prepares one card (text closure, images) for a route input, keeping a few nearby
 * cards ready; the page and the list's overlay both read the card through this one path.
 */
export function useCardContent(
  input: CardRouteInput,
  standalone = false,
): Pick<
  CardViewProps,
  | "client"
  | "preparedImages"
  | "onPrefetch"
  | "pending"
  | "showPending"
  | "status"
  | "catalog"
  | "resolved"
  | "routeError"
  | "onRetry"
  | "generation"
> {
  const { client, status } = useCardSnapshot(standalone)
  const [attempt, setAttempt] = useState(0)
  const language = useTextLanguage()
  const [prepared, setPrepared] = useState(() => new Map<string, CardContent>())
  const preparedRef = useRef(prepared)
  const visited = useRef(new Set<string>())
  const completedEditions = useRef(new Set<string>())
  useEffect(() => {
    preparedRef.current = prepared
  }, [prepared])
  const inputKey = cardContentKey(client, input, language, attempt)
  const retained = lastPrepared.get(client)
  const cached = prepared.get(inputKey) ?? (retained?.key === inputKey ? retained.value : undefined)
  useEffect(() => {
    if (cached) lastPrepared.set(client, { key: inputKey, value: cached })
  }, [client, inputKey, cached])
  const [located, setLocated] = useState<{
    key: string
    value?: CardContent
    error?: unknown
  } | null>(null)
  const [named, setNamed] = useState<{
    key: string
    value: LocatedCard
    client: SnapshotClient
  }>()
  if (cached && located?.key !== inputKey) setLocated({ key: inputKey, value: cached })
  const snapshot = client.snapshot()
  const manifestHash = snapshot?.manifestHash
  useEffect(() => {
    if (!manifestHash || cached) return
    const abort = new AbortController()
    const { signal } = abort
    const active = () => !signal.aborted && client.snapshot()?.manifestHash === manifestHash
    const loading = locateCard(client, input).then((value) => {
      if (!active()) return null
      if (standalone)
        setNamed({
          key: inputKey,
          value,
          client: pinCardClient(client, value.snapshot, value.printing.cardId),
        })
      return prepareCardContent(client, value, language, undefined, signal)
    })
    void loading.then(
      (value) => {
        if (active() && value) {
          // A failed image index stays uncached so returning to the card retries it.
          if (!value.images.failed)
            setPrepared((previous) => {
              const next = new Map(previous).set(inputKey, value)
              if (next.size > PREPARED_CARDS) next.delete(next.keys().next().value ?? "")
              return next
            })
          setLocated({ key: inputKey, value })
        }
      },
      (error: unknown) => {
        if (active()) setLocated({ key: inputKey, error })
      },
    )
    return () => {
      abort.abort()
    }
  }, [client, manifestHash, inputKey, input, language, cached, standalone])
  const current = cached !== undefined || located?.key === inputKey
  const previous = located?.value
  // Keep the already rendered, pinned card while its destination joins its own fragments; a
  // destination edition that failed to load has nothing to switch to, so its error replaces it.
  const retain =
    previous?.client.base === client.base &&
    (previous.snapshot.manifestHash === manifestHash ||
      (standalone && !manifestHash && status.state !== "error"))
  const result = cached ? { key: inputKey, value: cached } : current || retain ? located : null
  const pending = !current
  const [pendingHint, setPendingHint] = useState<{ input: CardRouteInput; key: string }>()
  useEffect(() => {
    if (!pending) return
    const timer = setTimeout(() => {
      setPendingHint({ input, key: inputKey })
    }, 200)
    return () => {
      clearTimeout(timer)
    }
  }, [pending, input, inputKey])
  useEffect(() => {
    if (current && result?.value) visited.current.add(inputKey)
    for (const key of visited.current) if (!prepared.has(key)) visited.current.delete(key)
  }, [current, result?.value, inputKey, prepared])
  const onPrefetch = useCallback(
    (targets: readonly PrefetchTarget[], signal: AbortSignal) => {
      const protectedKeys = new Set([
        inputKey,
        ...targets
          .filter((target) => target.neighbour)
          .map(({ summary }) => cardContentKey(client, summaryRoute(summary), language, attempt)),
      ])
      return prefetchCards(
        client,
        targets.filter(({ summary, neighbour }) => {
          const key = cardContentKey(client, summaryRoute(summary), language, attempt)
          return !preparedRef.current.has(key) && (neighbour || !completedEditions.current.has(key))
        }),
        language,
        signal,
        (target, value) => {
          if (signal.aborted || client.snapshot()?.manifestHash !== manifestHash) return
          const key = cardContentKey(client, target, language, attempt)
          completedEditions.current.add(key)
          setPrepared((previous) => {
            if (signal.aborted) return previous
            const next = new Map(previous).set(key, value)
            while (next.size > PREPARED_CARDS) {
              const candidates = [...next.keys()].filter(
                (candidate) => !protectedKeys.has(candidate),
              )
              const oldest =
                candidates.find((candidate) => !visited.current.has(candidate)) ?? candidates[0]
              if (oldest === undefined) break
              next.delete(oldest)
            }
            return next.has(key) ? next : previous
          })
        },
      )
    },
    [client, inputKey, language, attempt, manifestHash],
  )
  const onRetry = useCallback(() => {
    void client.reload().then(() => {
      setAttempt((value) => value + 1)
    })
  }, [client])
  useEffect(() => {
    if (!standalone || (!result?.error && status.state !== "error")) return
    window.addEventListener("online", onRetry)
    return () => {
      window.removeEventListener("online", onRetry)
    }
  }, [onRetry, result?.error, standalone, status.state])
  const name = pending && named?.key === inputKey ? named : undefined
  return {
    client: result?.value?.client ?? name?.client ?? client,
    preparedImages: result?.value?.images,
    onPrefetch,
    pending,
    showPending: pendingHint?.input === input && pendingHint.key === inputKey,
    status,
    catalog: result?.value?.catalog ?? name?.value.catalog ?? null,
    resolved: result?.value?.printing ?? name?.value.printing,
    routeError: result?.error,
    onRetry,
    generation: standalone ? (result?.value ? result.key : inputKey) : undefined,
  }
}
