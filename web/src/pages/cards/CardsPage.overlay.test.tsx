import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { keepPagesBeside, type ListEntryState } from "../../app/listEntryState"
import { routes } from "../../app/routes"
import {
  type CardOpenMode,
  type CardsLayout,
  DEFAULT_PREFS,
  prefsStore,
  recentStore,
} from "../../settings"
import { readPrefs } from "../../settings/prefs-read-write"
import { renderRoutes } from "../../test-utils"
import { TestAppWorker } from "../../test-utils/app-workers"

// The first case pays for the cold snapshot load, which stretches on a busy machine.
vi.setConfig({ testTimeout: 15_000 })

beforeEach(() => {
  vi.stubGlobal("Worker", TestAppWorker)
  // jsdom never decodes images; the card content waits on decode before it commits.
  Object.defineProperty(HTMLImageElement.prototype, "decode", {
    configurable: true,
    value: () => Promise.resolve(),
  })
})

const stubImage = ({ width, height, seed }: { width: number; height: number; seed: number }) =>
  Promise.resolve(
    new TextEncoder().encode(`stub:${String(width)}x${String(height)}:${String(seed)}`),
  )
const built = await buildSnapshot({ encodeImage: stubImage })

// jsdom has no layout: the window width the drawer fits itself to comes from this switch.
let desktop = true
// Whether the window is wide enough for the filter sidebar (the 1180px query).
let sidebarWidth = false
const matchMedia = (query: string): MediaQueryList =>
  ({
    matches: sidebarWidth && query.includes("1180px"),
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    dispatchEvent: () => false,
  }) as unknown as MediaQueryList

beforeAll(() => {
  vi.stubGlobal("fetch", (input: RequestInfo | URL) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    const bytes = built.files.get(url.replace(/^.*\/cdn\//u, ""))
    return Promise.resolve(
      bytes ? new Response(bytes.slice().buffer) : new Response(null, { status: 404 }),
    )
  })
  vi.stubGlobal("matchMedia", matchMedia)
})
afterAll(() => {
  vi.unstubAllGlobals()
})
afterEach(() => {
  desktop = true
  sidebarWidth = false
  prefsStore.set(DEFAULT_PREFS)
  recentStore.clear()
})

function resizeWindow(width: number) {
  vi.stubGlobal("innerWidth", width)
  window.dispatchEvent(new Event("resize"))
}

async function open(path: string, mode: CardOpenMode, cardsLayout: CardsLayout = "filterLeft") {
  // Most cases are about the drawer itself, so it stays on the right unless a case picks a side.
  prefsStore.set({
    uiLanguage: "zh-TW",
    cardOpenMode: mode,
    nameDisplay: "translated",
    cardsLayout,
  })
  vi.stubGlobal("innerWidth", desktop ? 1440 : 390)
  const rendered = await renderRoutes(routes, { initialEntries: [path] })
  // Scoping avoids computing accessible names for the collapsed filter panel on every retry.
  const classes = await screen.findByRole(
    "group",
    { name: "職業", hidden: true },
    { timeout: 8000 },
  )
  await within(classes).findAllByRole("button", { name: "精靈", hidden: true }, { timeout: 4000 })
  return rendered
}

function cellLink(key: string): HTMLElement {
  const link = document.querySelector<HTMLElement>(`a[data-result-key="${key}"]`)
  if (!link) throw new Error(`missing result cell ${key}`)
  return link
}

async function cells(): Promise<HTMLElement[]> {
  return waitFor(() => {
    const links = [...document.querySelectorAll<HTMLElement>("a[data-result-key]")]
    expect(links.length).toBeGreaterThan(1)
    return links
  })
}

// Panel and history cases pin card-number order instead of depending on the set-sort default.
const panel = () => screen.getByRole("complementary", { name: "單卡面板" })
const noPanel = () => screen.queryByRole("complementary", { name: "單卡面板" })

describe("the layout setting", () => {
  it.each([
    ["cardLeft", "left", "right"],
    ["filterLeft", "right", "left"],
  ] as const)(
    "with %s docks the card drawer on the %s and the filter sidebar on the %s",
    async (cardsLayout, drawerSide, sidebarEdge) => {
      sidebarWidth = true
      prefsStore.set({ uiLanguage: "zh-TW", cardsLayout })
      vi.stubGlobal("innerWidth", 1440)
      await renderRoutes(routes, { initialEntries: ["/cards?q=bp01&sort=no%3Aasc&card=BP01-001"] })
      await screen.findByRole("complementary", { name: "單卡面板" })
      expect(panel()).toHaveAttribute("data-side", drawerSide)
      await userEvent.click(screen.getByRole("button", { name: "篩選" }))
      expect(screen.getByRole("complementary", { name: "篩選條件" })).toHaveAttribute(
        "data-edge",
        sidebarEdge,
      )
    },
  )

  it("keeps the search filter button available while the sidebar opens and closes", async () => {
    sidebarWidth = true
    await open("/cards", "panel")
    const toggle = screen.getByRole("button", { name: "篩選" })
    expect(toggle).toHaveAttribute("aria-expanded", "true")
    expect(screen.getByRole("combobox", { name: "再依" })).toHaveValue("no")
    await userEvent.click(toggle)
    expect(toggle).toHaveAttribute("aria-expanded", "false")
    expect(screen.queryByRole("combobox", { name: "再依" })).not.toBeInTheDocument()
    await userEvent.click(toggle)
    expect(toggle).toHaveAttribute("aria-expanded", "true")
    expect(screen.getByRole("combobox", { name: "再依" })).toHaveValue("no")
  })

  it("below sidebar width there is no sidebar, but the drawer still follows the setting", async () => {
    await open("/cards?q=bp01&sort=no%3Aasc&card=BP01-001", "panel", "cardLeft")
    expect(panel()).toHaveAttribute("data-side", "left")
    expect(screen.queryByRole("complementary", { name: "篩選條件" })).not.toBeInTheDocument()
  })
})

describe("opening a card beside the results", () => {
  it.each(["grid", "table", "list"])(
    "opens the clicked %s cell in the side panel, replaces it with the next click and marks the cell",
    async (view) => {
      const { router } = await open(`/cards?q=bp01&sort=no%3Aasc&view=${view}`, "panel")
      const user = userEvent.setup()
      const [first, second] = await cells()
      if (!first || !second) throw new Error("missing cells")
      const firstKey = first.getAttribute("data-result-key") ?? ""
      const secondKey = second.getAttribute("data-result-key") ?? ""
      await user.click(first)
      expect(router.state.location.pathname).toBe("/cards")
      expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-001")
      expect(router.state.location.state).toMatchObject({
        overlay: { resultKey: firstKey, pushed: true },
      })
      const aside = panel()
      expect(aside).toHaveFocus()
      await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
      expect(cellLink(firstKey)).toHaveAttribute("aria-current", "true")

      // The results stay: another click swaps the card without a second history entry.
      const entries = router.state.location.key
      await user.click(cellLink(secondKey))
      expect(router.state.historyAction).toBe("REPLACE")
      expect(router.state.location.key).not.toBe(entries)
      expect(new URLSearchParams(router.state.location.search).get("card")).not.toBe("BP01-001")
      expect(cellLink(secondKey)).toHaveAttribute("aria-current", "true")
      expect(cellLink(firstKey)).not.toHaveAttribute("aria-current")
      await waitFor(() => {
        expect(within(panel()).queryByRole("heading", { name: "試作見習兵" })).toBeNull()
      })
    },
  )

  it("also opens the panel with a set filter", async () => {
    const { router } = await open("/cards?set=bp01", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    expect(router.state.location.pathname).toBe("/cards")
    expect(router.state.location.search).toBe("?set=bp01&card=BP01-001")
    await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
  })

  it("closes with Escape and gives focus back to the cell, popping the entry it pushed", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    const key = first.getAttribute("data-result-key") ?? ""
    await user.click(first)
    await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    await user.keyboard("{Escape}")
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
    expect(router.state.historyAction).toBe("POP")
    expect(cellLink(key)).toHaveFocus()
  })

  it("closes when the browser goes back, and the close button replaces a shared link's URL", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc&card=BP01-002", "panel")
    const user = userEvent.setup()
    await within(panel()).findByRole("heading", { name: "試作隊長" }, { timeout: 5000 })
    // No entry was pushed for a URL that arrived open: closing rewrites it in place.
    await user.click(within(panel()).getByRole("button", { name: "關閉面板" }))
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
    expect(router.state.historyAction).toBe("REPLACE")

    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    await act(() => router.navigate(-1))
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
  })

  it("copies the card page's own address and opens that page in full", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    // user-event installs a clipboard stub the test reads back.
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const aside = panel()
    await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    await user.click(within(aside).getByRole("button", { name: "複製連結" }))
    expect(await screen.findByText("已複製這張卡的連結")).toBeInTheDocument()
    expect(await navigator.clipboard.readText()).toBe("http://localhost:3000/cards/BP01-001")

    await user.click(within(aside).getByRole("button", { name: "全螢幕顯示" }))
    // The page replaces the short address with its canonical one (number plus name slug) as soon
    // as the card is prepared, possibly before the first check: wait for the settled address.
    await waitFor(() => {
      expect(router.state.location.pathname).toBe(
        `/cards/BP01-001/${encodeURIComponent("試作の見習い兵")}`,
      )
    })
    expect(router.state.location.state).toMatchObject({
      background: "?q=bp01&sort=no%3Aasc%2Cset%3Aasc",
      source: "results",
      resultKey: "p:bp01-001",
    })
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
  })

  // What width the drawer and the frame share at each window width is `effectiveDrawerWidth`'s
  // contract (card-overlay.test.ts); the real geometry is checked in a browser by
  // `bun run check:drawer`. Here: the preference the keyboard writes, and the frame that a saved
  // width no longer fits.
  it("saves the width the keyboard sets and falls back to the modal when the window is too narrow", async () => {
    await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const handle = within(panel()).getByRole("separator", { name: "調整抽屜寬度" })
    handle.focus()
    await user.keyboard("{ArrowLeft}")
    expect(readPrefs().drawerWidth).toBe(640)
    await user.keyboard("{ArrowRight}{ArrowRight}")
    expect(readPrefs().drawerWidth).toBe(600)

    // A saved width wider than the window allows still shows the drawer, not a broken frame.
    prefsStore.set({ drawerWidth: 1200 })
    act(() => {
      resizeWindow(1180)
    })
    expect(panel()).toBeInTheDocument()
    expect(screen.queryByRole("dialog", { name: "單卡面板" })).toBeNull()

    // Below the room for a drawer plus usable results the card becomes a modal instead.
    act(() => {
      resizeWindow(900)
    })
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(screen.getByRole("dialog", { name: "單卡面板" })).toHaveAttribute("open")
    expect(readPrefs().drawerWidth).toBe(1200)
  })

  it("keeps the card's result cell and the return focus when another printing is chosen", async () => {
    const { router } = await open("/cards?q=bp01-002&unit=card", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    const key = first.getAttribute("data-result-key") ?? ""
    expect(key).toBe("c:bp01-002")
    await user.click(first)
    const aside = panel()
    await within(aside).findByRole("heading", { name: "試作隊長" }, { timeout: 5000 })
    const pill = await within(aside).findByRole("link", { name: /^BP01-002a/u }, { timeout: 5000 })
    await user.click(pill)
    await waitFor(() => {
      expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-002a")
    })
    expect(router.state.historyAction).toBe("PUSH")
    expect(router.state.location.state).toMatchObject({
      overlay: { resultKey: key, opener: key, pushed: true, previous: "p:bp01-002" },
    })
    expect(cellLink(key)).toHaveAttribute("aria-current", "true")
    await within(aside).findByRole("button", { name: "下一張" }, { timeout: 5000 })
    await waitFor(() => {
      expect(within(aside).getByRole("button", { name: "下一張" })).toBeEnabled()
    })
    await user.keyboard("{Escape}")
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(cellLink(key)).toHaveFocus()
  })

  it.each(["panel", "modal"] as const)(
    "stacks a printing switch in the %s and goes back when the switch returns to the previous printing",
    async (mode) => {
      const { router } = await open("/cards?q=bp01-002&unit=card", mode)
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      await user.click(first)
      const frame = () => (mode === "panel" ? panel() : screen.getByRole("dialog"))
      await within(frame()).findByRole("heading", { name: "試作隊長" }, { timeout: 5000 })
      const opened = router.state.location.key
      const pill = (no: RegExp) =>
        within(frame()).findByRole("link", { name: no }, { timeout: 5000 })
      await user.click(await pill(/^BP01-002a/u))
      await waitFor(() => {
        expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-002a")
      })
      expect(router.state.historyAction).toBe("PUSH")
      await user.click(await pill(/^BP01-002 /u))
      await waitFor(() => {
        expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-002")
      })
      expect(router.state.historyAction).toBe("POP")
      expect(router.state.location.key).toBe(opened)
    },
  )

  it("keeps the printing it was pushed from through previous and next", async () => {
    const { router } = await open("/cards?q=bp01-002&unit=card", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const aside = panel()
    await user.click(
      await within(aside).findByRole("link", { name: /^BP01-002a/u }, { timeout: 5000 }),
    )
    await waitFor(() => {
      expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-002a")
    })
    const next = await within(aside).findByRole("button", { name: "下一張" })
    await waitFor(() => {
      expect(next).toBeEnabled()
    })
    await user.click(next)
    expect(router.state.historyAction).toBe("REPLACE")
    expect(router.state.location.state).toMatchObject({ overlay: { previous: "p:bp01-002" } })
  })

  it.each([
    ["card", "printing", "c:bp01-001", "p:bp01-001"],
    ["printing", "card", "p:bp01-001", "c:bp01-001"],
  ] as const)(
    "follows the open card to its %s → %s cell when the row unit changes",
    async (from, to, before, after) => {
      const { router } = await open(
        `/cards?q=bp01${from === "card" ? "&unit=card" : ""}&sort=no%3Aasc`,
        "panel",
      )
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      expect(first.getAttribute("data-result-key")).toBe(before)
      await user.click(first)
      const aside = panel()
      await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
      await user.click(screen.getByRole("button", { name: "篩選" }))
      await user.selectOptions(screen.getByRole("combobox", { name: "顯示方式" }), to)
      await user.click(
        within(screen.getByRole("dialog", { name: "篩選條件" })).getByRole("button", {
          name: "關閉",
        }),
      )
      await waitFor(() => {
        expect(new URLSearchParams(router.state.location.search).get("unit")).toBe(
          to === "card" ? "card" : null,
        )
      })
      await waitFor(() => {
        expect(cellLink(after)).toHaveAttribute("aria-current", "true")
      })
      expect(document.querySelectorAll("a[data-result-key][aria-current]")).toHaveLength(1)
      await waitFor(() => {
        expect(within(panel()).getByRole("button", { name: "下一張" })).toBeEnabled()
      })
      await user.keyboard("{Escape}")
      await waitFor(() => {
        expect(noPanel()).toBeNull()
      })
      expect(cellLink(after)).toHaveFocus()
    },
  )

  it.each([
    ["card", "printing", "c:bp01-001", "p:bp01-001", "p:bp01-002"],
    ["printing", "card", "p:bp01-001", "c:bp01-001", "c:bp01-002"],
  ] as const)(
    "returns to the opening cell, not the card moved to, after a %s → %s unit change",
    async (from, to, opened, openerAfter, shownAfter) => {
      const { router } = await open(
        `/cards?q=bp01${from === "card" ? "&unit=card" : ""}&sort=no%3Aasc`,
        "panel",
      )
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      expect(first.getAttribute("data-result-key")).toBe(opened)
      await user.click(first)
      const aside = panel()
      await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
      const next = await within(aside).findByRole("button", { name: "下一張" }, { timeout: 5000 })
      await waitFor(() => {
        expect(next).toBeEnabled()
      })
      await user.click(next)
      await within(aside).findByRole("heading", { name: "試作隊長" }, { timeout: 5000 })
      await user.click(screen.getByRole("button", { name: "篩選" }))
      await user.selectOptions(screen.getByRole("combobox", { name: "顯示方式" }), to)
      await user.click(
        within(screen.getByRole("dialog", { name: "篩選條件" })).getByRole("button", {
          name: "關閉",
        }),
      )
      await waitFor(() => {
        expect(new URLSearchParams(router.state.location.search).get("unit")).toBe(
          to === "card" ? "card" : null,
        )
      })
      // The shown card is marked in the new unit; focus will go back to where it started.
      await waitFor(() => {
        expect(cellLink(shownAfter)).toHaveAttribute("aria-current", "true")
      })
      await user.keyboard("{Escape}")
      await waitFor(() => {
        expect(noPanel()).toBeNull()
      })
      expect(cellLink(openerAfter)).toHaveFocus()
    },
  )

  it.each([
    ["sort", "sort=cost%3Aasc%2Cset%3Aasc"],
    ["view", "sort=no%3Aasc%2Cset%3Aasc&view=table"],
  ] as const)(
    "keeps the card through a %s change, yet back closes it and back again is the old list",
    async (change, expected) => {
      sidebarWidth = true
      const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      await user.click(first)
      await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
      if (change === "sort") {
        await user.click(screen.getByRole("button", { name: "篩選" }))
        await user.selectOptions(screen.getByRole("combobox", { name: "排序" }), "cost")
      } else await user.click(screen.getByRole("radio", { name: "表格" }))
      await waitFor(() => {
        expect(router.state.location.search).toBe(`?q=bp01&${expected}&card=BP01-001`)
      })
      expect(panel()).toBeInTheDocument()
      expect(router.state.location.state).toMatchObject({ overlay: { pushed: true } })

      await act(() => router.navigate(-1))
      await waitFor(() => {
        expect(noPanel()).toBeNull()
      })
      expect(router.state.location.search).toBe(`?q=bp01&${expected}`)
      await act(() => router.navigate(-1))
      expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
      expect(noPanel()).toBeNull()
    },
  )

  it("names the English edition in a copied link", async () => {
    await open("/cards?q=bp01&sort=no%3Aasc&ed=en", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const aside = panel()
    await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    await user.click(within(aside).getByRole("button", { name: "複製連結" }))
    expect(await screen.findByText("已複製這張卡的連結")).toBeInTheDocument()
    expect(await navigator.clipboard.readText()).toBe(
      "http://localhost:3000/cards/BP01EN-001?ed=en",
    )
  })

  it("walks the results with previous and next inside the panel", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const aside = panel()
    await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    const next = await within(aside).findByRole("button", { name: "下一張" })
    await waitFor(() => {
      expect(next).toBeEnabled()
    })
    await user.click(next)
    expect(router.state.historyAction).toBe("REPLACE")
    expect(router.state.location.pathname).toBe("/cards")
    await within(aside).findByRole("heading", { name: "試作隊長" }, { timeout: 5000 })
    expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-002")
    expect(cellLink("p:bp01-002")).toHaveAttribute("aria-current", "true")
  })

  it("scrolls the results just far enough to keep the next card's cell in view", async () => {
    await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    // jsdom has no layout: the second cell sits below the window and moves with the scroll.
    let scrolled = 0
    const scrollBy = vi.spyOn(window, "scrollBy").mockImplementation((options?: unknown) => {
      scrolled += (options as ScrollToOptions | undefined)?.top ?? 0
    })
    const below = cellLink("p:bp01-002").closest("li")
    if (!below) throw new Error("missing cell")
    vi.spyOn(below, "getBoundingClientRect").mockImplementation(
      () => new DOMRect(0, 1000 - scrolled, 200, 300),
    )
    await user.click(cellLink("p:bp01-001"))
    const aside = panel()
    await within(aside).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    expect(scrollBy).not.toHaveBeenCalled()
    const next = await within(aside).findByRole("button", { name: "下一張" })
    await waitFor(() => {
      expect(next).toBeEnabled()
    })
    await user.click(next)
    await waitFor(() => {
      expect(scrollBy).toHaveBeenCalledWith({ top: 532 })
    })
    // jsdom's window is 768px tall: the cell's bottom edge (1300) comes up to it.
    expect(scrolled).toBe(532)
    scrollBy.mockRestore()
  })

  it("keeps loaded pages with their own entry when history skips another view", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    await act(() => router.navigate(-1))
    await user.click(screen.getByRole("radio", { name: "表格" }))
    await user.click(cellLink("p:bp01-001"))
    await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    const { pathname, search } = router.state.location
    const state = router.state.location.state as ListEntryState
    const listId = state.overlay?.listId
    if (listId === undefined) throw new Error("missing list id")
    keepPagesBeside(listId, 2)
    await act(() =>
      router.navigate(pathname + search, { replace: true, state: { ...state, pages: 2 } }),
    )
    await act(() => router.navigate(-2))
    await waitFor(() => {
      expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
    })
    const older = router.state.location.state as ListEntryState
    await act(() => router.navigate(1))
    await waitFor(() => {
      expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc%2Cset%3Aasc&view=table")
      const current = router.state.location.state as ListEntryState
      expect({ olderPages: older.pages, currentPages: current.pages }).toEqual({
        olderPages: 1,
        currentPages: 2,
      })
    })
  }, 15_000)

  it.each([
    { leave: "back closes it, and again after forward", how: "back" },
    { leave: "it turns into its page first", how: "page" },
    { leave: "the view changes beside it first", how: "view" },
  ])(
    "keeps pages loaded beside the card when $leave",
    async ({ how }) => {
      const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "panel")
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      await user.click(first)
      await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
      if (how === "view") await user.click(screen.getByRole("radio", { name: "表格" }))
      // What loading another page beside the card does: the card's own entry and the list's note.
      const loadBeside = async (pages: number) => {
        const { pathname, search } = router.state.location
        const state = router.state.location.state as ListEntryState
        const listId = state.overlay?.listId
        if (listId === undefined) throw new Error("missing list id")
        keepPagesBeside(listId, pages)
        await act(() =>
          router.navigate(pathname + search, { replace: true, state: { ...state, pages } }),
        )
      }
      const list =
        how === "view" ? "?q=bp01&sort=no%3Aasc%2Cset%3Aasc&view=table" : "?q=bp01&sort=no%3Aasc"
      await loadBeside(2)
      if (how === "page") {
        act(() => {
          prefsStore.set({ cardOpenMode: "page" })
        })
        await waitFor(() => {
          expect(router.state.location.pathname).toContain("/cards/BP01-001")
        })
      }
      await act(() => router.navigate(-1))
      await waitFor(() => {
        expect(router.state.location).toMatchObject({ search: list, state: { pages: 2 } })
      })
      if (how === "page") {
        await waitFor(() => {
          expect(cellLink("p:bp01-001")).toHaveFocus()
          expect(cellLink("p:bp01-001")).toHaveClass("ring-text-1")
        })
      }
      if (how === "view") {
        await act(() => router.navigate(1))
        await within(panel()).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
        act(() => {
          prefsStore.set({ cardOpenMode: "page" })
        })
        await waitFor(() => {
          expect(router.state.location.pathname).toContain("/cards/BP01-001/")
        })
        await act(() => router.navigate(-1))
        await waitFor(
          () => {
            expect(cellLink("p:bp01-001")).toHaveFocus()
          },
          { timeout: 5000 },
        )
      }
      if (how !== "back") return
      // Writing the pages back replaces the list's entry; forward to the card still finds it.
      await act(() => router.navigate(1))
      await waitFor(() => {
        expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-001")
      })
      await loadBeside(3)
      await act(() => router.navigate(-1))
      await waitFor(() => {
        expect(router.state.location).toMatchObject({ search: list, state: { pages: 3 } })
      })
    },
    15_000,
  )
})

describe("opening a card over the results", () => {
  it("opens a modal that Escape closes", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "modal")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    const dialog = screen.getByRole("dialog", { name: "單卡面板" })
    expect(dialog).toHaveAttribute("open")
    expect(noPanel()).toBeNull()
    await within(dialog).findByRole("heading", { name: "試作見習兵" }, { timeout: 5000 })
    expect(new URLSearchParams(router.state.location.search).get("card")).toBe("BP01-001")
    fireEvent(dialog, new Event("cancel", { cancelable: true }))
    await waitFor(() => {
      expect(dialog).not.toHaveAttribute("open")
    })
    expect(router.state.location.search).toBe("?q=bp01&sort=no%3Aasc")
  })

  it("falls back to the modal on a narrow screen, even when the panel is chosen", async () => {
    desktop = false
    await open("/cards?q=bp01&sort=no%3Aasc", "panel")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    expect(screen.getByRole("dialog", { name: "單卡面板" })).toHaveAttribute("open")
    expect(noPanel()).toBeNull()
  })

  it.each([
    [true, "complementary"],
    [false, "dialog"],
  ] as const)(
    "picks the frame by screen width when the preference is auto (desktop: %s)",
    async (wide, role) => {
      desktop = wide
      await open("/cards?q=bp01&sort=no%3Aasc", "auto")
      const user = userEvent.setup()
      const [first] = await cells()
      if (!first) throw new Error("missing cell")
      await user.click(first)
      expect(screen.getByRole(role, { name: "單卡面板" })).toBeInTheDocument()
    },
  )
})

describe("opening a suggested card", () => {
  async function pickSuggestion(text: string) {
    const user = userEvent.setup()
    const input = screen.getByRole("combobox", { name: "搜尋卡片" })
    await user.clear(input)
    await user.type(input, text)
    await waitFor(
      () => {
        expect(screen.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
      },
      {
        timeout: 4000,
      },
    )
    await user.keyboard("{ArrowDown}{Enter}")
    return input
  }

  it("opens the side panel on the typed text's list and back keeps the text", async () => {
    const { router } = await open("/cards?q=bp01", "panel")
    await act(() => router.navigate("/cards?q=bp01", { replace: true, state: { pages: 2 } }))
    const input = await pickSuggestion("bp01-51")
    await within(panel()).findByRole("heading", { name: "試作聖堂騎士" }, { timeout: 5000 })
    expect(router.state.location.pathname).toBe("/cards")
    expect(router.state.location.search).toBe("?q=bp01-51&card=BP01-051")
    expect(router.state.location.state).toMatchObject({
      pages: 1,
      overlay: { source: "suggest", resultKey: "p:bp01-051", pushed: true },
    })
    await act(() => router.navigate(-1))
    await waitFor(() => {
      expect(noPanel()).toBeNull()
    })
    expect(router.state.location.search).toBe("?q=bp01-51")
    expect(router.state.location.state).toMatchObject({ pages: 1 })
    expect(input).toHaveValue("bp01-51")
    await act(() => router.navigate(1))
    const listId = (router.state.location.state as ListEntryState).overlay?.listId
    await pickSuggestion("bp01-51")
    expect(router.state.historyAction).toBe("REPLACE")
    expect(router.state.location.state).toMatchObject({ overlay: { listId, pushed: true } })
    act(() => {
      prefsStore.set({ cardOpenMode: "page" })
    })
    await waitFor(() => {
      expect(router.state.location.pathname).toMatch(/^\/cards\/BP01-051/u)
    })
    expect(router.state.location.state).toMatchObject({ source: "suggest" })
  }, 15_000)

  it("keeps one bottom bar over a phone modal: previous, a deck slot without a control, next", async () => {
    desktop = false
    await open("/cards", "auto")
    await pickSuggestion("bp01-05")
    const dialog = await screen.findByRole("dialog", { name: "單卡面板" })
    const previous = await within(dialog).findByRole("button", { name: "上一張" })
    const next = within(dialog).getByRole("button", { name: "下一張" })
    expect(previous.parentElement).toBe(next.parentElement)
    expect(previous.parentElement?.querySelector("[data-deck-slot]")).toHaveAttribute(
      "aria-hidden",
      "true",
    )
    expect(previous.parentElement?.querySelectorAll("button, a, [tabindex]")).toHaveLength(2)
    // Only the side rail's navigation is left; the bottom one does not show over the modal.
    expect(screen.getAllByRole("navigation", { name: "主要導覽" })).toHaveLength(1)
  }, 15_000)
})

describe("opening a card as its page", () => {
  it("navigates to the card page when the preference says so", async () => {
    const { router } = await open("/cards?q=bp01&sort=no%3Aasc", "page")
    const user = userEvent.setup()
    const [first] = await cells()
    if (!first) throw new Error("missing cell")
    await user.click(first)
    await screen.findByRole("heading", { name: "試作見習兵" })
    // Prepared cards can canonicalize before the click completes; assert the final route.
    await waitFor(() => {
      expect(decodeURIComponent(router.state.location.pathname)).toBe(
        "/cards/BP01-001/試作の見習い兵",
      )
    })
    expect(router.state.location.state).toMatchObject({
      source: "results",
      resultKey: "p:bp01-001",
    })
  })

  it("turns a shared panel URL into the card page", async () => {
    prefsStore.set({ uiLanguage: "zh-TW", cardOpenMode: "page", nameDisplay: "translated" })
    const { router } = await renderRoutes(routes, {
      initialEntries: ["/cards?q=bp01&card=BP01-002"],
    })
    await screen.findByRole("heading", { name: "試作隊長" })
    await waitFor(() => {
      expect(decodeURIComponent(router.state.location.pathname)).toBe("/cards/BP01-002/試作の隊長")
    })
    expect(router.state.historyAction).toBe("REPLACE")
  })
})
