import { render, waitFor } from "@testing-library/react"
import { createMemoryRouter, RouterProvider } from "react-router"
import { afterEach, beforeEach, expect, it, vi } from "vitest"

import { recoverChunkErrors } from "./chunk-recovery"

let stop: AbortController

// The recovery records its retries per tab; each test starts in a fresh tab.
function freshSessionStorage(): Storage {
  const items = new Map<string, string>()
  return {
    get length() {
      return items.size
    },
    key: (index) => [...items.keys()][index] ?? null,
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => {
      items.set(key, value)
    },
    removeItem: (key) => {
      items.delete(key)
    },
    clear: () => {
      items.clear()
    },
  }
}

beforeEach(() => {
  stop = new AbortController()
  vi.stubGlobal("sessionStorage", freshSessionStorage())
  const script = document.createElement("script")
  script.type = "module"
  script.src = "https://example.com/assets/index-aaaaaaaa.js"
  document.head.append(script)
})

afterEach(() => {
  stop.abort()
  document.head.replaceChildren()
  vi.unstubAllGlobals()
})

// Vite's preload helper dispatches vite:preloadError, then rejects the import with the payload.
function viteImportFailure(error: Error) {
  return async () => {
    // The import fails after a network round trip, once the navigation is under way.
    await new Promise((resolve) => setTimeout(resolve, 0))
    const event = new Event("vite:preloadError", { cancelable: true })
    Object.assign(event, { payload: error })
    window.dispatchEvent(event)
    throw error
  }
}

function setUp(probeStatus: number, lazy: () => Promise<never>) {
  const probe = vi
    .fn<typeof fetch>()
    .mockImplementation(() => Promise.resolve(new Response(null, { status: probeStatus })))
  vi.stubGlobal("fetch", probe)
  const router = createMemoryRouter([
    { path: "/", Component: () => null },
    { path: "/settings", lazy },
  ])
  const report = vi.fn()
  const reload = vi.fn()
  const onError = recoverChunkErrors(router, report, { reload, signal: stop.signal })
  render(<RouterProvider router={router} {...(onError === undefined ? {} : { onError })} />)
  return { router, report, reload, probe }
}

it("reloads without reporting when a deployment retired the build", async () => {
  const error = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const { router, report, reload } = setUp(404, viteImportFailure(error))

  await router.navigate("/settings")
  await waitFor(() => {
    expect(reload).toHaveBeenCalledOnce()
  })
  expect(router.state.errors).not.toBeNull()
  expect(report).not.toHaveBeenCalled()
})

it("reports failures while the build still serves its entry, reloading only once", async () => {
  const first = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const page = setUp(200, viteImportFailure(first))
  await page.router.navigate("/settings")
  await waitFor(() => {
    expect(page.reload).toHaveBeenCalledOnce()
  })
  expect(page.report).toHaveBeenCalledExactlyOnceWith(first)

  // The reloaded page runs the same build and fails again: no second reload.
  stop.abort()
  stop = new AbortController()
  const second = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const reloaded = setUp(200, viteImportFailure(second))
  await reloaded.router.navigate("/settings")
  await waitFor(() => {
    expect(reloaded.report).toHaveBeenCalledExactlyOnceWith(second)
  })
  expect(reloaded.reload).not.toHaveBeenCalled()
})

it("reports other route errors as before", async () => {
  const error = new Error("render failure")
  const { router, report, reload, probe } = setUp(404, () => Promise.reject(error))

  await router.navigate("/settings")
  await waitFor(() => {
    expect(report).toHaveBeenCalledExactlyOnceWith(error)
  })
  expect(probe).not.toHaveBeenCalled()
  expect(reload).not.toHaveBeenCalled()
})

it("reloads once for failures that land together", async () => {
  const first = new TypeError("Failed to fetch dynamically imported module: A")
  const second = new TypeError("Failed to fetch dynamically imported module: B")
  const { router, report, reload } = setUp(404, () =>
    Promise.all([viteImportFailure(first)(), viteImportFailure(second)()]).then(() => {
      throw new Error("unreachable")
    }),
  )

  await router.navigate("/settings")
  await waitFor(() => {
    expect(reload).toHaveBeenCalledOnce()
  })
  await new Promise((resolve) => setTimeout(resolve, 10))
  expect(reload).toHaveBeenCalledOnce()
  expect(report).not.toHaveBeenCalled()
})
