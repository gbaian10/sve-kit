const FOLLOW_LIMIT_MS = 1500
const STABLE_FRAMES = 3
const SCROLL_KEYS = new Set([" ", "ArrowDown", "ArrowUp", "End", "Home", "PageDown", "PageUp"])

interface Span {
  readonly top: number
  readonly bottom: number
}

// An oversized cell that already fills the band has as much space as it can get.
function nearestDelta(span: Span, band: Span): number {
  const above = span.top - band.top
  const below = span.bottom - band.bottom
  if (above < 0 && below > 0) return 0
  if (above < 0) return Math.max(above, below)
  if (below > 0) return Math.min(above, below)
  return 0
}

export function resultCell(
  root: HTMLElement | null,
  key: string | undefined,
): HTMLElement | undefined {
  if (key === undefined || key === "") return undefined
  return [...(root?.querySelectorAll<HTMLElement>("a[data-result-key]") ?? [])].find(
    (link) => link.getAttribute("data-result-key") === key,
  )
}

function windowBand(root: HTMLElement, left: number, right: number): Span {
  const header = root.querySelector("[data-results-header]")?.getBoundingClientRect().bottom ?? 0
  let bottom = window.innerHeight
  for (const bar of document.querySelectorAll("[data-bottom-bar]")) {
    const rect = bar.getBoundingClientRect()
    // A landscape phone's rail spans the whole height; only a bar along the bottom covers rows.
    if (rect.top > window.innerHeight / 2 && rect.left < right && rect.right > left)
      bottom = Math.min(bottom, rect.top)
  }
  return { top: Math.max(0, header), bottom }
}

function innerScroller(element: Element): HTMLElement | null {
  const scroller = element.closest<HTMLElement>("[data-list-scroll]")
  if (!scroller || scroller.scrollHeight <= scroller.clientHeight) return null
  return ["auto", "scroll"].includes(getComputedStyle(scroller).overflowY) ? scroller : null
}

// The fixed list row height lets a mounted row locate one outside the rendered range.
function estimatedRow(root: HTMLElement, index: number): { span: Span; row: Element } | undefined {
  const row = root.querySelector("[data-card-list] tbody tr[aria-rowindex]")
  const rowIndex = Number(row?.getAttribute("aria-rowindex")) - 2
  if (!row || !Number.isInteger(rowIndex)) return undefined
  const rect = row.getBoundingClientRect()
  const top = rect.top + (index - rowIndex) * rect.height
  return { span: { top, bottom: top + rect.height }, row }
}

export function followCell(root: HTMLElement, key: string, index: number | undefined): () => void {
  let frame: number
  let stable = 0
  const started = performance.now()
  const input = new AbortController()
  const stop = () => {
    cancelAnimationFrame(frame)
    input.abort()
  }
  const options = { capture: true, passive: true, signal: input.signal }
  window.addEventListener("wheel", stop, options)
  window.addEventListener("pointerdown", stop, options)
  window.addEventListener("touchmove", stop, options)
  window.addEventListener(
    "keydown",
    (event) => {
      if (SCROLL_KEYS.has(event.key)) stop()
    },
    options,
  )
  // Rendering nearby rows can replace their estimated heights after a scroll.
  const step = () => {
    const link = resultCell(root, key)
    const element = link?.closest("li, tr") ?? link
    const target = element
      ? { span: element.getBoundingClientRect(), row: element }
      : index === undefined
        ? undefined
        : estimatedRow(root, index)
    if (!target) {
      stop()
      return
    }
    let { top, bottom } = target.span
    let moved = false
    const scroller = innerScroller(target.row)
    if (scroller) {
      const box = scroller.getBoundingClientRect()
      const head = scroller.querySelector("thead")?.getBoundingClientRect().height ?? 0
      const inside = box.top + scroller.clientTop
      const delta = nearestDelta(
        { top, bottom },
        { top: inside + head, bottom: inside + scroller.clientHeight },
      )
      if (Math.abs(delta) > 1) {
        const before = scroller.scrollTop
        scroller.scrollTop += delta
        const offset = scroller.scrollTop - before
        top -= offset
        bottom -= offset
        moved = offset !== 0
      }
    }
    const { left, right } = target.row.getBoundingClientRect()
    const delta = nearestDelta({ top, bottom }, windowBand(root, left, right))
    if (Math.abs(delta) > 1) {
      const before = window.scrollY
      window.scrollBy({ top: delta })
      moved ||= window.scrollY !== before
    }
    stable = moved || !element ? 0 : stable + 1
    if (stable >= STABLE_FRAMES || performance.now() - started > FOLLOW_LIMIT_MS) stop()
    else if (!input.signal.aborted) frame = requestAnimationFrame(step)
  }
  frame = requestAnimationFrame(step)
  return stop
}
