import { RouterProvider } from "react-router"

import { routes } from "./app/routes"
import { createSiteRouter, reportRouterError } from "./app/sentry-browser"
import { reloadOnceForChunkError } from "./settings"

const router = createSiteRouter(routes)

window.addEventListener("vite:preloadError", () => {
  const entry = document.querySelector<HTMLScriptElement>('script[type="module"][src]')
  if (!entry) return
  const failedAt = (router.state.navigation.location ?? router.state.location).key
  void reloadOnceForChunkError(
    entry.src,
    () => {
      window.location.reload()
    },
    () => router.state.navigation.state === "idle" && router.state.location.key === failedAt,
  )
})

export function App() {
  return (
    <RouterProvider
      router={router}
      {...(reportRouterError === undefined ? {} : { onError: reportRouterError })}
    />
  )
}
