import { RouterProvider } from "react-router"

import { recoverChunkErrors } from "./app/chunk-recovery"
import { routes } from "./app/routes"
import { createSiteRouter, reportRouterError } from "./app/sentry-browser"

const router = createSiteRouter(routes)
const { onPreloadError, onRouterError } = recoverChunkErrors(router, reportRouterError, () => {
  window.location.reload()
})
window.addEventListener("vite:preloadError", onPreloadError)

export function App() {
  return <RouterProvider router={router} onError={onRouterError} />
}
