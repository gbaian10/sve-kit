import { recoverFromChunkError } from "../settings"
import { reloadUnlessPrefetchError } from "./route-preload"

interface RouterView {
  readonly state: {
    readonly location: { readonly key: string }
    readonly navigation: {
      readonly state: string
      readonly location?: { readonly key: string } | undefined
    }
  }
}

type Report = (error: unknown) => void

/**
 * Recovers from build chunks a later deployment removed, and returns the router's error reporter
 * with those errors left out: the recovery reports them itself once it knows they are not a
 * deployment change that a reload fixes.
 */
export function recoverChunkErrors(
  router: RouterView,
  report: Report | undefined,
  {
    reload = () => {
      window.location.reload()
    },
    signal,
  }: { reload?: () => void; signal?: AbortSignal } = {},
): Report | undefined {
  const recovering = new WeakSet<object>()
  let reloading = false
  window.addEventListener(
    "vite:preloadError",
    (event) => {
      const entry = document.querySelector<HTMLScriptElement>('script[type="module"][src]')
      if (!entry) return
      const error = event.payload
      // Vite rejects the import with this object after the event, so the router sees it later.
      recovering.add(error)
      const failedAt = (router.state.navigation.location ?? router.state.location).key
      reloadUnlessPrefetchError(error, router.state.navigation.state !== "idle", () => {
        void recoverFromChunkError(
          entry.src,
          () => router.state.navigation.state === "idle" && router.state.location.key === failedAt,
        ).then((recovery) => {
          if (reloading) return
          if (recovery.report) report?.(error)
          if (!recovery.reload) return
          reloading = true
          reload()
        })
      })
    },
    signal && { signal },
  )
  return (
    report &&
    ((error) => {
      if (typeof error !== "object" || error === null || !recovering.has(error)) report(error)
    })
  )
}
