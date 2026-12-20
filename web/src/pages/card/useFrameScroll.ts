import { type RefObject, useCallback, useLayoutEffect, useRef } from "react"

// Scroll position left on each history entry, so back lands where the reader was (in memory only:
// a reload starts every card at the top).
const leftAt = new Map<string, number>()
const MAX_ENTRIES = 200

/** The element the card drawer or modal scrolls in: the drawer marks it, the modal's is its parent. */
function scrollerOf(node: Element): HTMLElement | null {
  const marked = node.closest<HTMLElement>("[data-card-scroll]")
  return marked ?? node.closest("[data-card-overlay]")?.parentElement ?? null
}

export function scrollToCardFace(article: HTMLElement | null, hash: string): boolean {
  if (!article || hash === "") return false
  const face = document.getElementById(hash.slice(1))
  if (!face || !article.contains(face)) return false
  face.scrollIntoView()
  return true
}

function holdHeight(article: HTMLElement, height: number | null) {
  article.style.minHeight = height === null ? "" : `${String(height)}px`
}

function scrollHeld(scroller: HTMLElement, article: HTMLElement, delta: number) {
  const target = scroller.scrollTop + delta
  scroller.scrollTop = target
  const short = target - scroller.scrollTop
  if (short <= 0.5) return
  // Late content can leave too little room to restore the reader's place.
  holdHeight(article, article.getBoundingClientRect().height + short)
  scroller.scrollTop = target
}

// The sticky header and footer move independently of the article's natural height.
function contentHeight(article: HTMLElement): number {
  let height = 0
  for (const child of article.children) {
    const { position } = getComputedStyle(child)
    if (position !== "absolute" && position !== "fixed")
      height += child.getBoundingClientRect().height
  }
  return height
}

export function useFrameScroll({
  article,
  active,
  pending,
  cardId,
  entryKey,
  faceHash = "",
}: {
  readonly article: RefObject<HTMLElement | null>
  readonly active: boolean
  readonly pending: boolean
  readonly cardId: string | undefined
  readonly entryKey: string
  readonly faceHash?: string
}) {
  const placed = useRef<{ entryKey: string; cardId: string } | null>(null)
  const viewport = useRef<{ top: number; height: number } | null>(null)
  const clickedPrinting = useRef<{ node: Element; top: number } | null>(null)
  const heldAnchor = useRef<{ node: Element; top: number } | null>(null)
  const realign = useRef<(() => void) | null>(null)
  const shown = !pending && cardId !== undefined
  useLayoutEffect(() => {
    const node = article.current
    if (!active || !shown || !node || placed.current?.entryKey === entryKey) return
    const previous = placed.current
    placed.current = { entryKey, cardId }
    const scroller = scrollerOf(node)
    const anchor = clickedPrinting.current
    clickedPrinting.current = null
    heldAnchor.current = null
    holdHeight(node, null)
    if (!scroller) return
    const before = viewport.current
    if (previous?.cardId === cardId && faceHash === "" && before) {
      holdHeight(node, before.height)
      scroller.scrollTop = before.top
      if (anchor?.node.isConnected && node.contains(anchor.node)) {
        scrollHeld(scroller, node, anchor.node.getBoundingClientRect().top - anchor.top)
        heldAnchor.current = anchor
      }
    } else {
      const saved = leftAt.get(entryKey)
      if (saved !== undefined) scrollHeld(scroller, node, saved - scroller.scrollTop)
      else if (!scrollToCardFace(node, faceHash) && previous && previous.cardId !== cardId)
        scroller.scrollTop = 0
    }
    viewport.current = { top: scroller.scrollTop, height: node.getBoundingClientRect().height }
  }, [article, active, shown, entryKey, cardId, faceHash])
  useLayoutEffect(() => {
    const node = article.current
    const scroller = node && active ? scrollerOf(node) : null
    if (!node || !scroller) return
    const showingEntry = () => placed.current?.entryKey === entryKey
    const maxScroll = () => scroller.scrollHeight - scroller.clientHeight
    const release = () => {
      if (scroller.scrollTop <= 0) {
        if (node.style.minHeight) holdHeight(node, null)
        return
      }
      if (!heldAnchor.current && !node.style.minHeight) return
      const bottom =
        scroller.getBoundingClientRect().top + scroller.clientTop + scroller.clientHeight
      const heightInView = bottom - node.getBoundingClientRect().top
      // A later shrink can clamp the view before another resize notification arrives.
      if (heldAnchor.current) holdHeight(node, heightInView)
      else if (contentHeight(node) >= heightInView) holdHeight(node, null)
    }
    const record = () => {
      viewport.current = { top: scroller.scrollTop, height: node.getBoundingClientRect().height }
    }
    const onScroll = () => {
      const top = scroller.scrollTop
      const before = viewport.current
      if (!showingEntry()) {
        // The reader can still move the visible card while the destination loads.
        if (before && before.top !== top) {
          clickedPrinting.current = null
          before.top = top
        }
        return
      }
      const hold = heldAnchor.current
      if (hold) {
        const drift = hold.node.isConnected
          ? hold.node.getBoundingClientRect().top - hold.top
          : Number.NaN
        // The browser's own scroll anchoring can move the view first and keep the link in place;
        // a block changing size can clamp the view at the content's end before any resize is seen.
        if (Number.isNaN(drift)) heldAnchor.current = null
        else if (Math.abs(drift) > 1) {
          const end = maxScroll()
          // Subtract the effect of scrolling to detect the link moving within the card.
          const clamped =
            before && (before.top > end + 1 || drift + top > before.top + 1) && top >= end - 1
          // Another block can resize before the scroll event for our previous adjustment.
          const unchanged = before && Math.abs(top - before.top) <= 1
          if (clamped || unchanged) scrollHeld(scroller, node, drift)
          else heldAnchor.current = null
        }
      }
      // Once the reader scrolls down again, let them reach the new card's actual end.
      if (node.style.minHeight && !heldAnchor.current && before && top > before.top)
        holdHeight(node, null)
      else release()
      leftAt.delete(entryKey)
      leftAt.set(entryKey, scroller.scrollTop)
      if (leftAt.size > MAX_ENTRIES) leftAt.delete(leftAt.keys().next().value ?? "")
      record()
    }
    const onResize = () => {
      if (!showingEntry()) return
      const hold = heldAnchor.current
      if (hold?.node.isConnected) {
        scrollHeld(scroller, node, hold.node.getBoundingClientRect().top - hold.top)
      } else heldAnchor.current = null
      release()
      record()
    }
    const onClick = (event: MouseEvent) => {
      if (!showingEntry()) return
      const link =
        event.target instanceof Element &&
        !(event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
          ? event.target.closest("a[data-card-printing]")
          : null
      clickedPrinting.current =
        link && node.contains(link) ? { node: link, top: link.getBoundingClientRect().top } : null
      if (clickedPrinting.current) record()
    }
    const onIntent = (event: Event) => {
      heldAnchor.current = null
      clickedPrinting.current = null
      // At the bottom a downward wheel can leave scrollTop unchanged, even with space held.
      if (
        event instanceof WheelEvent &&
        event.deltaY > 0 &&
        showingEntry() &&
        scroller.scrollTop >= maxScroll() - 1
      )
        holdHeight(node, null)
    }
    realign.current = onResize
    const resize = new ResizeObserver(onResize)
    for (const child of node.children) resize.observe(child)
    resize.observe(node)
    resize.observe(scroller)
    const intents = ["wheel", "touchstart", "keydown", "pointerdown"] as const
    scroller.addEventListener("scroll", onScroll, { passive: true })
    scroller.addEventListener("click", onClick, { capture: true })
    for (const type of intents) scroller.addEventListener(type, onIntent, { passive: true })
    return () => {
      realign.current = null
      resize.disconnect()
      scroller.removeEventListener("scroll", onScroll)
      scroller.removeEventListener("click", onClick, { capture: true })
      for (const type of intents) scroller.removeEventListener(type, onIntent)
    }
  }, [article, active, shown, entryKey])
  return useCallback(() => {
    realign.current?.()
  }, [])
}
