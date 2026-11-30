import { createBrowserRouter, createPath, RouterProvider } from "react-router"

import { routes } from "./app/routes"
import { reloadOnceForChunkError } from "./settings"

const router = createBrowserRouter(routes)

window.addEventListener("vite:preloadError", () => {
  const entry = document.querySelector<HTMLScriptElement>('script[type="module"][src]')
  if (!entry) return
  void reloadOnceForChunkError(entry.src, () => {
    // A lazy route can fail before the router writes its destination to browser history.
    const pending = router.state.navigation.location
    const current = new URL(window.location.href)
    if (pending && createPath(pending) !== createPath(current))
      window.location.replace(current.origin + createPath(pending))
    else window.location.reload()
  })
})

export function App() {
  return <RouterProvider router={router} />
}
