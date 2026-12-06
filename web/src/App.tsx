import { RouterProvider } from "react-router"

import { recoverChunkErrors } from "./app/chunk-recovery"
import { routes } from "./app/routes"
import { createSiteRouter, reportRouterError } from "./app/sentry-browser"

const router = createSiteRouter(routes)
const onError = recoverChunkErrors(router, reportRouterError)

export function App() {
  return <RouterProvider router={router} {...(onError === undefined ? {} : { onError })} />
}
