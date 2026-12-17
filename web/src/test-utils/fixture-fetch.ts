import { vi } from "vitest"

import { buildSnapshot } from "../../scripts/fixture/build"

/** Answers a path first; `undefined` hands it back to the snapshot files. */
type Route = (path: string) => Response | Promise<Response> | undefined

/** Answers `fetch` from snapshot files keyed by their path under `/cdn/`; anything else is a 404. */
export function serveFiles(files: ReadonlyMap<string, Uint8Array>, route?: Route) {
  vi.stubGlobal("fetch", (input: RequestInfo | URL) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const path = url.replace(/^.*\/cdn\//u, "")
    const routed = route?.(path)
    if (routed) return Promise.resolve(routed)
    const bytes = files.get(path)
    return Promise.resolve(
      bytes ? new Response(bytes.slice().buffer) : new Response(null, { status: 404 }),
    )
  })
}

let extraRoute: Route | undefined

/** Lets a test answer some URLs itself (an API, say); `undefined` hands them back to the fixture. */
export function routeFixtureFetch(route: Route | undefined) {
  extraRoute = route
}

/** Builds the synthetic snapshot once and answers `fetch` from it, like the page tests do. */
export async function stubFixtureFetch() {
  const built = await buildSnapshot({
    encodeImage: ({ width, height, seed }) =>
      Promise.resolve(
        new TextEncoder().encode(`stub:${String(width)}x${String(height)}:${String(seed)}`),
      ),
  })
  serveFiles(built.files, (path) => extraRoute?.(path))
}
