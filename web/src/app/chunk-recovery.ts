import type { DataRouter } from "react-router"

import { recoverFromChunkError } from "../settings"
import { reloadUnlessPrefetchError } from "./route-preload"

type Report = (error: unknown) => void

interface ChunkFailure {
  readonly entry: string
  handledAt?: string
}

export function recoverChunkErrors(
  router: DataRouter,
  report: Report | undefined,
  reload: () => void,
) {
  const failures = new WeakMap<object, ChunkFailure>()
  let reloading: "reload-current" | "reload-retired" | undefined

  function recover(error: object, failure: ChunkFailure, failedAt: string) {
    if (failure.handledAt === failedAt) return
    failure.handledAt = failedAt
    void recoverFromChunkError(
      failure.entry,
      () => router.state.navigation.state === "idle" && router.state.location.key === failedAt,
    ).then((recovery) => {
      if (recovery === "entry-already-retried") {
        // Another failure in this document may have just scheduled the retired build's reload.
        if (reloading !== "reload-retired") report?.(error)
        return
      }
      if (recovery !== "reload-retired") report?.(error)
      if (recovery === "report" || reloading) return
      reloading = recovery
      reload()
    })
  }

  function onPreloadError(event: WindowEventMap["vite:preloadError"]) {
    const error: unknown = event.payload
    if (typeof error !== "object" || error === null) return
    const entry = document.querySelector<HTMLScriptElement>('script[type="module"][src]')
    if (!entry) return

    // Vite rejects with this same object after dispatching the event.
    const failure = failures.get(error) ?? { entry: entry.src }
    failures.set(error, failure)
    const failedAt = (router.state.navigation.location ?? router.state.location).key
    reloadUnlessPrefetchError(error, false, () => {
      if (router.state.navigation.location?.key !== failedAt) {
        recover(error, failure, failedAt)
        return
      }
      // Other loaders can keep the navigation pending after this import fails.
      const unsubscribe = router.subscribe((state) => {
        if (state.navigation.location?.key === failedAt) return
        unsubscribe()
        recover(error, failure, failedAt)
      })
    })
  }

  function onRouterError(error: unknown) {
    if (typeof error === "object" && error !== null) {
      const failure = failures.get(error)
      if (failure) {
        recover(error, failure, router.state.location.key)
        return
      }
    }
    report?.(error)
  }

  return { onPreloadError, onRouterError }
}
