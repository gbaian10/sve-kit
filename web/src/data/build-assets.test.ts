import { afterEach, expect, it, vi } from "vitest"

import { isBuildEntryMissing } from "./build-assets"

afterEach(() => {
  vi.unstubAllGlobals()
})

it("asks the network for the entry under a URL no cache can hold", async () => {
  const entry = "https://example.com/assets/index-aaaaaaaa.js"
  // A restored tab can use a cached URL even when fetch requests no-store.
  const cachedUrls = new Map([[entry, 200]])
  let deployedStatus = 404
  vi.stubGlobal(
    "fetch",
    vi.fn<typeof fetch>((input, init) => {
      const url = new URL(input instanceof Request ? input.url : input)
      expect(url.origin + url.pathname).toBe(entry)
      expect(init?.method).toBe("HEAD")
      const status = cachedUrls.get(url.href) ?? deployedStatus
      cachedUrls.set(url.href, status)
      return Promise.resolve(new Response(null, { status }))
    }),
  )

  await expect(isBuildEntryMissing(entry)).resolves.toBe(true)
  deployedStatus = 200
  await expect(isBuildEntryMissing(entry)).resolves.toBe(false)
})
