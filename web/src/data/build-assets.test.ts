import { afterEach, expect, it, vi } from "vitest"

import { isBuildEntryMissing } from "./build-assets"

afterEach(() => {
  vi.unstubAllGlobals()
})

it("asks the network for the entry under a URL no cache can hold", async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(new Response(null, { status: 404 }))
    .mockResolvedValueOnce(new Response(null, { status: 200 }))
  vi.stubGlobal("fetch", fetcher)
  const entry = "https://example.com/assets/index-aaaaaaaa.js"

  await expect(isBuildEntryMissing(entry)).resolves.toBe(true)
  await expect(isBuildEntryMissing(entry)).resolves.toBe(false)

  const urls = fetcher.mock.calls.map(([url]) => new URL(url as URL))
  expect(urls.map((url) => url.origin + url.pathname)).toEqual([entry, entry])
  // A tab restored from the HTTP cache answers a cached URL from that cache even under no-store.
  expect(urls[0]?.search).not.toBe("")
  expect(urls[0]?.search).not.toBe(urls[1]?.search)
  expect(fetcher.mock.calls[0]?.[1]).toMatchObject({ method: "HEAD", cache: "no-store" })
})
