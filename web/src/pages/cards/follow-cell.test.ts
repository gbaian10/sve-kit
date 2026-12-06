import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { followCell } from "./follow-cell"

function results(top: number, height: number) {
  const root = document.createElement("div")
  const header = document.createElement("div")
  header.setAttribute("data-results-header", "")
  vi.spyOn(header, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 200, 150))
  const card = document.createElement("a")
  card.setAttribute("data-result-key", "card")
  root.append(header, card)
  let scrolled = 0
  const scroll = (delta: number) => {
    scrolled += delta
  }
  vi.spyOn(window, "scrollBy").mockImplementation((options?: unknown) => {
    scroll((options as ScrollToOptions | undefined)?.top ?? 0)
  })
  vi.spyOn(card, "getBoundingClientRect").mockImplementation(
    () => new DOMRect(0, top - scrolled, 200, height),
  )
  return { root, card, scroll }
}

describe("following a result cell", () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.stubGlobal("innerHeight", 900)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  })

  it.each([
    ["already visible", 280, 300, 280],
    ["below the viewport", 800, 300, 600],
    ["under the sticky header", 50, 300, 150],
    ["taller than the visible area", 400, 1000, 150],
    ["already filling the visible area", 140, 800, 140],
  ] as const)("places a cell %s at the nearest visible position", (_, top, height, expected) => {
    const { root, card } = results(top, height)
    const stop = followCell(root, "card", undefined)
    vi.advanceTimersByTime(100)
    expect(card.getBoundingClientRect().top).toBe(expected)
    stop()
  })

  it("lets the reader scroll while estimated heights are still settling", () => {
    const { root, card, scroll } = results(800, 300)
    const stop = followCell(root, "card", undefined)
    vi.advanceTimersToNextFrame()
    expect(card.getBoundingClientRect().bottom).toBe(900)

    // The reader scrolls away from the selection before the next correction.
    window.dispatchEvent(new WheelEvent("wheel", { deltaY: -100 }))
    scroll(-100)
    vi.advanceTimersByTime(100)
    expect(card.getBoundingClientRect().bottom).toBe(1000)
    stop()
  })
})
