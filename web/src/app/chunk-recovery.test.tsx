import { act, render, waitFor } from "@testing-library/react"
import { createMemoryRouter, type RouteObject, RouterProvider } from "react-router"
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from "vitest"

import { recoverChunkErrors } from "./chunk-recovery"

beforeEach(() => {
  // eslint-disable-next-line no-restricted-globals -- Give each case a fresh browser session.
  sessionStorage.clear()
  const script = document.createElement("script")
  script.type = "module"
  script.src = "https://example.com/assets/index-aaaaaaaa.js"
  document.head.append(script)
  onTestFinished(() => {
    script.remove()
  })
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

// Vite's preload helper dispatches vite:preloadError, then rejects the import with the payload.
function viteImportFailure(error: unknown) {
  return async () => {
    // The import fails after a network round trip, once the navigation is under way.
    await new Promise((resolve) => setTimeout(resolve, 0))
    const event = new Event("vite:preloadError", { cancelable: true })
    Object.assign(event, { payload: error })
    window.dispatchEvent(event)
    throw error
  }
}

function setUp(route: RouteObject, fetchEntry: typeof fetch) {
  const probe = vi.fn(fetchEntry)
  vi.stubGlobal("fetch", probe)
  const router = createMemoryRouter([{ path: "/", Component: () => null }, route])
  const report = vi.fn()
  const reload = vi.fn()
  const { onPreloadError, onRouterError } = recoverChunkErrors(router, report, reload)
  window.addEventListener("vite:preloadError", onPreloadError)
  const { unmount } = render(<RouterProvider router={router} onError={onRouterError} />)
  const close = () => {
    window.removeEventListener("vite:preloadError", onPreloadError)
    unmount()
    router.dispose()
  }
  onTestFinished(close)
  return { router, report, reload, probe, close }
}

function settingsPage(probeStatus: number, lazy: () => Promise<never>) {
  return setUp({ path: "/settings", lazy }, () =>
    Promise.resolve(new Response(null, { status: probeStatus })),
  )
}

it("reloads without reporting when a deployment retired the build", async () => {
  const error = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const page = settingsPage(404, viteImportFailure(error))

  await page.router.navigate("/settings")
  await waitFor(() => {
    expect(page.reload).toHaveBeenCalledOnce()
  })
  expect(page.report).not.toHaveBeenCalled()

  page.close()
  const retryError = new TypeError("Still running the retired SettingsPage")
  const reloaded = settingsPage(404, viteImportFailure(retryError))
  await reloaded.router.navigate("/settings")
  await waitFor(() => {
    expect(reloaded.report).toHaveBeenCalledExactlyOnceWith(retryError)
  })
  expect(reloaded.reload).not.toHaveBeenCalled()
})

it("reports failures while the build still serves its entry, reloading only once", async () => {
  const first = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const page = settingsPage(200, viteImportFailure(first))
  await page.router.navigate("/settings")
  await waitFor(() => {
    expect(page.reload).toHaveBeenCalledOnce()
  })
  expect(page.report).toHaveBeenCalledExactlyOnceWith(first)

  // The reloaded page runs the same build and fails again: no second reload.
  page.close()
  const second = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const reloaded = settingsPage(200, viteImportFailure(second))
  await reloaded.router.navigate("/settings")
  await waitFor(() => {
    expect(reloaded.report).toHaveBeenCalledExactlyOnceWith(second)
  })
  expect(reloaded.reload).not.toHaveBeenCalled()
})

it("reports other route errors as before", async () => {
  const error = new Error("render failure")
  const { router, report, reload, probe } = settingsPage(404, () => Promise.reject(error))

  await router.navigate("/settings")
  await waitFor(() => {
    expect(report).toHaveBeenCalledExactlyOnceWith(error)
  })
  expect(probe).not.toHaveBeenCalled()
  expect(reload).not.toHaveBeenCalled()
})

it("lets the router report a primitive rejection from Vite", async () => {
  const reason = "failed to evaluate the module"
  const { router, report, reload, probe } = settingsPage(404, viteImportFailure(reason))

  await router.navigate("/settings")
  expect(report).toHaveBeenCalledExactlyOnceWith(reason)
  expect(probe).not.toHaveBeenCalled()
  expect(reload).not.toHaveBeenCalled()
})

it.each([404, 200])(
  "reloads once for concurrent failures after a %i entry probe",
  async (status) => {
    vi.useFakeTimers()
    const first = new TypeError("Failed to fetch dynamically imported module: A")
    const second = new TypeError("Failed to fetch dynamically imported module: B")
    const { router, report, reload } = settingsPage(status, async () => {
      const firstImport = viteImportFailure(first)()
      const secondImport = viteImportFailure(second)()
      await Promise.allSettled([firstImport, secondImport])
      return firstImport
    })

    await act(async () => {
      const navigation = router.navigate("/settings")
      await vi.runAllTimersAsync()
      await navigation
    })
    expect(reload).toHaveBeenCalledOnce()
    expect(report.mock.calls).toEqual(status === 404 ? [] : [[first], [second]])
  },
)

it("reports a concurrent network failure while a retired entry is reloading", async () => {
  vi.useFakeTimers()
  const retired = new TypeError("Failed to fetch dynamically imported module: A")
  const network = new TypeError("Failed to fetch dynamically imported module: B")
  const entry = Promise.withResolvers<Response>()
  const failedProbe = Promise.withResolvers<Response>()
  const fetchEntry = vi
    .fn<typeof fetch>()
    .mockReturnValueOnce(entry.promise)
    .mockReturnValueOnce(failedProbe.promise)
  const { router, report, reload } = setUp(
    {
      path: "/settings",
      lazy: async () => {
        const [result] = await Promise.all([
          viteImportFailure(retired)(),
          viteImportFailure(network)(),
        ])
        return result
      },
    },
    fetchEntry,
  )

  await act(async () => {
    const navigation = router.navigate("/settings")
    await vi.runAllTimersAsync()
    await navigation
    entry.resolve(new Response(null, { status: 404 }))
    await vi.runAllTimersAsync()
    expect(reload).toHaveBeenCalledOnce()
    failedProbe.reject(new TypeError("Failed to fetch"))
    await vi.runAllTimersAsync()
  })
  expect(reload).toHaveBeenCalledOnce()
  expect(report).toHaveBeenCalledExactlyOnceWith(network)
})

it("waits for a sibling route to finish before recovering the failed navigation", async () => {
  vi.useFakeTimers()
  const layout = Promise.withResolvers<{ Component: () => null }>()
  const error = new TypeError("Failed to fetch dynamically imported module: RulesPage")
  const { router, report, reload } = setUp(
    {
      path: "/rules",
      lazy: () => layout.promise,
      children: [{ index: true, lazy: viteImportFailure(error) }],
    },
    () => Promise.resolve(new Response(null, { status: 404 })),
  )

  await act(async () => {
    const navigation = router.navigate("/rules")
    await vi.runAllTimersAsync()
    expect(reload).not.toHaveBeenCalled()
    layout.resolve({ Component: () => null })
    await navigation
  })
  expect(router.state.location.pathname).toBe("/rules")
  expect(reload).toHaveBeenCalledOnce()
  expect(report).not.toHaveBeenCalled()
})

it("reports the error without reloading if the reader leaves during the probe", async () => {
  const response = Promise.withResolvers<Response>()
  const error = new TypeError("Failed to fetch dynamically imported module: SettingsPage")
  const { router, report, reload } = setUp(
    { path: "/settings", lazy: viteImportFailure(error) },
    () => response.promise,
  )

  await router.navigate("/settings")
  await router.navigate("/")
  response.resolve(new Response(null, { status: 404 }))
  await waitFor(() => {
    expect(report).toHaveBeenCalledExactlyOnceWith(error)
  })
  expect(reload).not.toHaveBeenCalled()
})
