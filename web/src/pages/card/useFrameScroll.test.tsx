import { act, fireEvent, render } from "@testing-library/react"
import { useRef } from "react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { useFrameScroll } from "./useFrameScroll"

interface Shown {
  readonly entryKey: string
  readonly cardId: string | undefined
  readonly pending: boolean
  readonly faceHash?: string
}

function Frame({
  entryKey,
  cardId,
  pending,
  faceHash = "",
  modal = false,
}: Shown & { readonly modal?: boolean }) {
  const article = useRef<HTMLElement>(null)
  useFrameScroll({ article, active: true, pending, cardId, entryKey, faceHash })
  const content = (
    <article ref={article} data-testid="article">
      <a href="#printing" data-card-printing="" data-testid="printing">
        printing
      </a>
      <section
        id="f:back"
        data-testid="content"
        ref={(node) => {
          if (node)
            node.scrollIntoView = () => {
              const scroller = node.closest<HTMLElement>("[data-testid='scroller']")
              if (scroller) scroller.scrollTop = 200
            }
        }}
      />
    </article>
  )
  // The modal's dialog body scrolls; it has no marker, the card's own wrapper sits inside it.
  return modal ? (
    <div data-testid="scroller">
      <div data-card-overlay="">{content}</div>
    </div>
  ) : (
    <div data-card-scroll="" data-testid="scroller">
      {content}
    </div>
  )
}

/** Reads the card at the scroller's current position, as the reader would have left it there. */
function setup(first: Shown, modal = false) {
  const view = render(<Frame {...first} modal={modal} />)
  const scroller = view.getByTestId("scroller")
  return {
    scroller,
    show: (next: Shown) => {
      view.rerender(<Frame {...next} modal={modal} />)
    },
    scrollTo: (top: number) => {
      scroller.scrollTop = top
      fireEvent.scroll(scroller)
    },
    article: view.getByTestId("article"),
    content: view.getByTestId("content"),
    link: view.getByTestId("printing"),
  }
}

// jsdom lays nothing out: tests place the elements they read by their test id.
const tops = new Map<string, number>()
const heights = new Map<string, number>()
function place(testId: string, top: number, height = 0) {
  tops.set(testId, top)
  heights.set(testId, height)
}
afterEach(() => {
  tops.clear()
  heights.clear()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})
function layout() {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    const id = this.dataset["testid"] ?? ""
    return DOMRect.fromRect({ y: tops.get(id) ?? 0, height: heights.get(id) ?? 0 })
  })
}

function scrollRange(frame: ReturnType<typeof setup>, initialHeight: number) {
  const viewHeight = 900
  let contentHeight = initialHeight
  let top = 0
  const height = () =>
    Math.max(contentHeight, Number.parseFloat(frame.article.style.minHeight) || 0)
  const clamp = (value: number) => Math.max(0, Math.min(value, height() - viewHeight))
  Object.defineProperties(frame.scroller, {
    clientHeight: { value: viewHeight },
    scrollHeight: { get: height },
    scrollTop: {
      get: () => (top = clamp(top)),
      set: (value: number) => {
        top = clamp(value)
      },
    },
  })
  vi.spyOn(frame.article, "getBoundingClientRect").mockImplementation(() =>
    DOMRect.fromRect({ y: -frame.scroller.scrollTop, height: height() }),
  )
  vi.spyOn(frame.content, "getBoundingClientRect").mockImplementation(() =>
    DOMRect.fromRect({ height: contentHeight }),
  )
  return (newHeight: number) => {
    contentHeight = newHeight
  }
}

function observeResizes() {
  const active = new Set<ResizeObserverCallback>()
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly callback: ResizeObserverCallback
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback
      }
      observe() {
        active.add(this.callback)
      }
      disconnect() {
        active.delete(this.callback)
      }
    },
  )
  return () => {
    act(() => {
      for (const callback of active) callback([], {} as ResizeObserver)
    })
  }
}

// History keys are unique per entry; the saved positions outlive a render, so each case gets its own.
let run = 0
beforeEach(() => {
  run += 1
})

const card = (entryKey: string, cardId: string, pending = false): Shown => ({
  entryKey: `${String(run)}:${entryKey}`,
  cardId,
  pending,
})

describe("scrolling inside the card frame", () => {
  it("opens another card at the top when its data was already loaded", () => {
    const frame = setup(card("a", "c:a"))
    frame.scrollTo(300)
    frame.show(card("b", "c:b"))
    expect(frame.scroller.scrollTop).toBe(0)
  })

  it("opens another card at the top when it had to be downloaded first", () => {
    const frame = setup(card("a", "c:a"))
    frame.scrollTo(300)
    // The old card stays on screen while the new one loads: no position of the new entry yet.
    frame.show({ ...card("b", "c:a"), pending: true })
    expect(frame.scroller.scrollTop).toBe(300)
    frame.show(card("b", "c:b"))
    expect(frame.scroller.scrollTop).toBe(0)
  })

  it.each([false, true])(
    "restores the position left on an entry when going back to it (downloaded again: %s)",
    (reload) => {
      const frame = setup(card("a", "c:a"))
      frame.scrollTo(300)
      frame.show(card("b", "c:b"))
      frame.scrollTo(40)
      if (reload) frame.show({ ...card("a", "c:b"), pending: true })
      // A pending card still shows the other one: scrolling it must not overwrite the entry's own.
      if (reload) frame.scrollTo(10)
      frame.show(card("a", "c:a"))
      expect(frame.scroller.scrollTop).toBe(300)
      frame.show(card("b", "c:b"))
      expect(frame.scroller.scrollTop).toBe(40)
    },
  )

  it("keeps the position when going back to another printing of the same card", () => {
    const frame = setup(card("a", "c:a"))
    frame.scrollTo(300)
    frame.show(card("b", "c:a"))
    frame.scrollTo(40)
    // Back to the printing it came from: the reader's place, not the one left on that entry.
    frame.show(card("a", "c:a"))
    expect(frame.scroller.scrollTop).toBe(40)
  })

  it("restores a different card's history position before its lower blocks are ready", () => {
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(850)
    frame.show(card("b", "c:b"))
    resizeContent(1400)
    frame.show(card("a", "c:a"))
    expect(frame.scroller.scrollTop).toBe(850)
    resizeContent(1800)
    expect(frame.scroller.scrollTop).toBe(850)
  })

  it("keeps where the reader scrolled while the next printing was loading", () => {
    const frame = setup(card("a", "c:a"), true)
    frame.scrollTo(300)
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a", true))
    frame.scrollTo(450)
    frame.show(card("b", "c:a"))
    expect(frame.scroller.scrollTop).toBe(450)
  })

  it("holds the clicked printing link where it was when the text above it changes", () => {
    layout()
    const frame = setup(card("a", "c:a"))
    frame.scrollTo(300)
    place("printing", 500)
    fireEvent.click(frame.link)
    // The new printing's text is 60px longer, so its link renders lower in the frame.
    place("printing", 560)
    frame.show(card("b", "c:a"))
    expect(frame.scroller.scrollTop).toBe(360)
  })

  it("keeps the scroll position on a shorter printing and gives back the real bottom on wheel", () => {
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(900)
    resizeContent(1600)
    frame.show(card("b", "c:a"))
    expect(frame.scroller.scrollTop).toBe(900)
    fireEvent.wheel(frame.scroller, { deltaY: 50 })
    expect(frame.scroller.scrollTop).toBe(700)
  })

  it("keeps the link in place when content below it is still loading near the bottom", () => {
    const frame = setup(card("a", "c:a"))
    scrollRange(frame, 1800)
    frame.scrollTo(900)
    let printingOffset = 1400
    vi.spyOn(frame.link, "getBoundingClientRect").mockImplementation(() =>
      DOMRect.fromRect({ y: printingOffset - frame.scroller.scrollTop }),
    )
    const linkTop = frame.link.getBoundingClientRect().top
    fireEvent.click(frame.link)
    printingOffset += 60
    frame.show(card("b", "c:a"))
    expect(frame.link.getBoundingClientRect().top).toBe(linkTop)
  })

  it("keeps the link in place when a block below it shrinks after the switch", () => {
    const resized = observeResizes()
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(900)
    vi.spyOn(frame.link, "getBoundingClientRect").mockImplementation(() =>
      DOMRect.fromRect({ y: 1400 - frame.scroller.scrollTop }),
    )
    const linkTop = frame.link.getBoundingClientRect().top
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))
    // The card's own rows already filled the view, so its held height was let go; then the next
    // printing's prices come in 400px shorter and the browser clamps the view before any resize.
    resized()
    resizeContent(1400)
    fireEvent.scroll(frame.scroller)
    expect(frame.link.getBoundingClientRect().top).toBe(linkTop)
    expect(frame.scroller.scrollTop).toBe(900)
  })

  it("lets an independent scroll to the bottom take over after a printing switch", () => {
    const frame = setup(card("a", "c:a"))
    scrollRange(frame, 1800)
    frame.scrollTo(600)
    vi.spyOn(frame.link, "getBoundingClientRect").mockImplementation(() =>
      DOMRect.fromRect({ y: 1100 - frame.scroller.scrollTop }),
    )
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))
    frame.scrollTo(900)
    expect(frame.scroller.scrollTop).toBe(900)
  })

  it("finishes the browser's compensation when growing content reaches the bottom first", () => {
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(900)
    let printingOffset = 1400
    vi.spyOn(frame.link, "getBoundingClientRect").mockImplementation(() =>
      DOMRect.fromRect({ y: printingOffset - frame.scroller.scrollTop }),
    )
    const linkTop = frame.link.getBoundingClientRect().top
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))

    // Prices above the link grow, but rows below it shrink before the browser can compensate.
    printingOffset += 200
    resizeContent(1930)
    frame.scrollTo(1030)
    expect(frame.link.getBoundingClientRect().top).toBe(linkTop)
  })

  it("keeps enough scroll range after the view follows content that grew above the link", () => {
    const resized = observeResizes()
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(900)
    let printingOffset = 1400
    vi.spyOn(frame.link, "getBoundingClientRect").mockImplementation(() =>
      DOMRect.fromRect({ y: printingOffset - frame.scroller.scrollTop }),
    )
    const linkTop = frame.link.getBoundingClientRect().top
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))
    printingOffset += 200
    resizeContent(2100)
    resized()
    expect(frame.link.getBoundingClientRect().top).toBe(linkTop)

    // A shorter footer must not clamp the view before the next resize notification.
    resizeContent(1930)
    expect(frame.link.getBoundingClientRect().top).toBe(linkTop)
  })

  it("keeps holding the link while blocks load, until something else moves the view", () => {
    layout()
    const resized = observeResizes()
    const frame = setup(card("a", "c:a"))
    Object.defineProperties(frame.scroller, {
      clientHeight: { value: 900 },
      scrollHeight: { value: 3000 },
    })
    frame.scrollTo(300)
    place("printing", 500)
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))
    place("printing", 540)
    resized()
    expect(frame.scroller.scrollTop).toBe(340)
    // Another block can resize before the scroll event from the first adjustment.
    place("printing", 520)
    fireEvent.scroll(frame.scroller)
    expect(frame.scroller.scrollTop).toBe(360)
    frame.scrollTo(100)
    place("printing", 580)
    resized()
    expect(frame.scroller.scrollTop).toBe(100)
  })

  it("keeps holding the link after the browser's own anchoring moved the view", () => {
    layout()
    const resized = observeResizes()
    const frame = setup(card("a", "c:a"))
    Object.defineProperties(frame.scroller, {
      clientHeight: { value: 900 },
      scrollHeight: { value: 3000 },
    })
    frame.scrollTo(300)
    place("printing", 500)
    fireEvent.click(frame.link)
    frame.show(card("b", "c:a"))
    // The browser may compensate for prices growing above the link before resizing is reported.
    frame.scrollTo(500)
    place("printing", 540)
    resized()
    expect(frame.scroller.scrollTop).toBe(540)
  })

  it("opens another card at the top without the height held for a printing", () => {
    const frame = setup(card("a", "c:a"))
    const resizeContent = scrollRange(frame, 1800)
    frame.scrollTo(900)
    resizeContent(1600)
    frame.show(card("b", "c:a"))
    frame.show(card("c", "c:c"))
    expect(frame.scroller.scrollTop).toBe(0)
    expect(frame.scroller.scrollHeight).toBe(1600)
  })

  it("keeps the position when another printing of the same card replaces the entry", () => {
    const frame = setup(card("a", "c:a"))
    frame.scrollTo(300)
    frame.show(card("b", "c:a"))
    expect(frame.scroller.scrollTop).toBe(300)
  })

  it("opens a referenced face and restores the position the reader left on back", () => {
    const target = { ...card("b", "c:b"), faceHash: "#f:back" }
    const frame = setup(card("a", "c:a"))
    frame.show(target)
    expect(frame.scroller.scrollTop).toBe(200)
    frame.scrollTo(330)
    frame.show(card("c", "c:c"))
    frame.show(target)
    expect(frame.scroller.scrollTop).toBe(330)
  })

  it("finds the scrolling body of the modal, which wraps the card without a marker", () => {
    const frame = setup(card("a", "c:a"), true)
    frame.scrollTo(300)
    frame.show(card("b", "c:b"))
    expect(frame.scroller.scrollTop).toBe(0)
    frame.show(card("a", "c:a"))
    expect(frame.scroller.scrollTop).toBe(300)
  })
})
