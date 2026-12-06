// A layout that never settles stops following instead of fighting the reader's own scrolling.
const FOLLOW_LIMIT_MS = 1500
const STABLE_FRAMES = 3

interface Span {
  readonly top: number
  readonly bottom: number
}

/**
 * How far to scroll so `span` lies inside `band`, moving as little as possible: nothing while it
 * already fits, and its top edge first when it is taller than the band.
 * @internal Exported for its own tests.
 */
export function nearestDelta(span: Span, band: Span): number {
  if (span.top < band.top) return span.top - band.top
  if (span.bottom > band.bottom) return Math.min(span.bottom - band.bottom, span.top - band.top)
  return 0
}

export function cellOf(root: HTMLElement | null, key: string | undefined): HTMLElement | undefined {
  if (key === undefined || key === "") return undefined
  return [...(root?.querySelectorAll<HTMLElement>("a[data-result-key]") ?? [])].find(
    (link) => link.getAttribute("data-result-key") === key,
  )
}

/** The window rows the results show in: below the sticky search header, above a bottom bar. */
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

/** The list view's own vertical scroller, when its wide table scrolls inside the page. */
function innerScroller(element: Element): HTMLElement | null {
  const scroller = element.closest<HTMLElement>("[data-list-scroll]")
  if (!scroller || scroller.scrollHeight <= scroller.clientHeight) return null
  return ["auto", "scroll"].includes(getComputedStyle(scroller).overflowY) ? scroller : null
}

/**
 * Where the list view's row `index` would be while the windowed list has not mounted it: measured
 * from a mounted row, since every list row has one height.
 */
function estimatedRow(root: HTMLElement, index: number): { span: Span; row: Element } | undefined {
  const row = root.querySelector("[data-card-list] tbody tr[aria-rowindex]")
  const rowIndex = Number(row?.getAttribute("aria-rowindex")) - 2
  if (!row || !Number.isInteger(rowIndex)) return undefined
  const rect = row.getBoundingClientRect()
  const top = rect.top + (index - rowIndex) * rect.height
  return { span: { top, bottom: top + rect.height }, row }
}

/**
 * Scrolls the result cell `key` into view the "nearest" way and keeps it there while rows near it
 * render: rows far from the viewport are laid out from estimates (content-visibility, the list
 * view's window), so one scroll rarely lands exactly. Returns the cancel function.
 */
export function followCell(root: HTMLElement, key: string, index: number | undefined): () => void {
  let frame: number
  let stable = 0
  const started = performance.now()
  const step = () => {
    const link = cellOf(root, key)
    const element = link?.closest("li, tr") ?? link
    const target = element
      ? { span: element.getBoundingClientRect(), row: element }
      : index === undefined
        ? undefined
        : estimatedRow(root, index)
    if (!target) return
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
        top -= scroller.scrollTop - before
        bottom -= scroller.scrollTop - before
        moved = true
      }
    }
    const { left, right } = target.row.getBoundingClientRect()
    const delta = nearestDelta({ top, bottom }, windowBand(root, left, right))
    if (Math.abs(delta) > 1) {
      window.scrollBy({ top: delta })
      moved = true
    }
    stable = moved || !element ? 0 : stable + 1
    if (stable >= STABLE_FRAMES || performance.now() - started > FOLLOW_LIMIT_MS) return
    frame = requestAnimationFrame(step)
  }
  frame = requestAnimationFrame(step)
  return () => {
    cancelAnimationFrame(frame)
  }
}
