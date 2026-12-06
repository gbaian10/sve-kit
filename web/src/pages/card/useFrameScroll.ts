import { type RefObject, useEffect, useLayoutEffect, useRef } from "react"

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

/** Holds the card at least this tall (null lets it go), so a shorter switch cannot pull the view up. */
function holdHeight(article: HTMLElement, height: number | null) {
  article.style.minHeight = height === null ? "" : `${String(height)}px`
}

/**
 * Scrolls by `delta` to keep a link in place. A card whose lower blocks are still loading can be too
 * short to scroll that far; it is held taller instead of letting the link drift until they load.
 */
function scrollHeld(scroller: HTMLElement, article: HTMLElement, delta: number) {
  const target = scroller.scrollTop + delta
  scroller.scrollTop = target
  const short = target - scroller.scrollTop
  if (short <= 0.5) return
  holdHeight(article, article.getBoundingClientRect().height + short)
  scroller.scrollTop = target
}

/** The card's own height without the space held for it: its laid-out rows, not its minimum. */
function contentHeight(article: HTMLElement): number {
  let height = 0
  for (const child of article.children) {
    const { position } = getComputedStyle(child)
    if (position !== "absolute" && position !== "fixed")
      height += child.getBoundingClientRect().height
  }
  return height
}

/**
 * Scroll rules inside the card drawer or modal. Another printing of the same card keeps the
 * reader's place, however it was reached (printing chips, thumbnails, back): the link they clicked
 * stays where it was on screen, and the card keeps the height it had until its new content fills
 * it, so blocks that load later neither push the view nor let it snap up. Another card opens at the
 * top, unless it is a history entry the reader left, which gets its position back. Both cached and
 * freshly downloaded cards pass here once their content is shown (`pending` false), so the outcome
 * does not depend on whether the data was already loaded.
 */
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
  // Where the shown entry was last seen; the next entry starts from it before its content settles.
  const seen = useRef<{ top: number; height: number } | null>(null)
  // The link the reader clicked and where it was on screen; dropped once they scroll themselves.
  const clicked = useRef<{ node: Element; top: number } | null>(null)
  // The clicked link is held in place while the switched printing's blocks finish loading, until
  // anything but the hold itself moves the view (`scrollTop` is where the hold last left it).
  const holding = useRef<{ node: Element; top: number; scrollTop: number } | null>(null)
  const shown = !pending && cardId !== undefined
  // The entry being shown; listeners read it here so they serve a new entry from its first frame.
  const latest = useRef(entryKey)
  useLayoutEffect(() => {
    latest.current = entryKey
  })
  useLayoutEffect(() => {
    const node = article.current
    if (!active || !shown || !node || placed.current?.entryKey === entryKey) return
    const previous = placed.current
    placed.current = { entryKey, cardId }
    const scroller = scrollerOf(node)
    const anchor = clicked.current
    clicked.current = null
    holding.current = null
    holdHeight(node, null)
    if (!scroller) return
    const before = seen.current
    if (previous?.cardId === cardId && faceHash === "") {
      if (!before) return
      holdHeight(node, before.height)
      scroller.scrollTop = before.top
      if (anchor?.node.isConnected && node.contains(anchor.node)) {
        scrollHeld(scroller, node, anchor.node.getBoundingClientRect().top - anchor.top)
        holding.current = { ...anchor, scrollTop: scroller.scrollTop }
      }
      return
    }
    const saved = leftAt.get(entryKey)
    if (saved !== undefined) scroller.scrollTop = saved
    else if (!scrollToCardFace(node, faceHash) && previous && previous.cardId !== cardId)
      scroller.scrollTop = 0
  }, [article, active, shown, entryKey, cardId, faceHash])
  useEffect(() => {
    const node = article.current
    const scroller = node && active ? scrollerOf(node) : null
    if (!node || !scroller) return
    // While another card loads the old one is still on screen: its position is not this entry's.
    const current = () => placed.current?.entryKey === latest.current
    // The held height goes once the card's own rows reach the bottom of the view (or the view is at
    // the top), so letting it go never moves what the reader sees.
    const release = () => {
      if (node.style.minHeight === "") return
      const bottom = scroller.getBoundingClientRect().top + scroller.clientHeight
      if (
        scroller.scrollTop <= 0 ||
        node.getBoundingClientRect().top + contentHeight(node) >= bottom
      )
        holdHeight(node, null)
    }
    const record = () => {
      seen.current = { top: scroller.scrollTop, height: node.getBoundingClientRect().height }
    }
    const onScroll = () => {
      if (!current()) return
      const hold = holding.current
      if (hold && Math.abs(scroller.scrollTop - hold.scrollTop) > 1) holding.current = null
      leftAt.delete(latest.current)
      leftAt.set(latest.current, scroller.scrollTop)
      if (leftAt.size > MAX_ENTRIES) leftAt.delete(leftAt.keys().next().value ?? "")
      release()
      record()
    }
    const onResize = () => {
      if (!current()) return
      const hold = holding.current
      if (hold?.node.isConnected) {
        scrollHeld(scroller, node, hold.node.getBoundingClientRect().top - hold.top)
        hold.scrollTop = scroller.scrollTop
      }
      release()
      record()
    }
    const onClick = (event: MouseEvent) => {
      const link = event.target instanceof Element ? event.target.closest("a[href]") : null
      clicked.current =
        link && node.contains(link) ? { node: link, top: link.getBoundingClientRect().top } : null
    }
    // The reader's own scrolling ends the hold at once (before its scroll event arrives) and makes
    // an earlier click's position stale.
    const onIntent = () => {
      holding.current = null
      clicked.current = null
    }
    // jsdom has no ResizeObserver; every supported browser does.
    const resize = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(onResize)
    for (const child of node.children) resize?.observe(child)
    resize?.observe(node)
    const intents = ["wheel", "touchstart", "keydown", "pointerdown"] as const
    scroller.addEventListener("scroll", onScroll, { passive: true })
    scroller.addEventListener("click", onClick, { capture: true })
    for (const type of intents) scroller.addEventListener(type, onIntent, { passive: true })
    if (current()) record()
    return () => {
      resize?.disconnect()
      scroller.removeEventListener("scroll", onScroll)
      scroller.removeEventListener("click", onClick, { capture: true })
      for (const type of intents) scroller.removeEventListener(type, onIntent)
    }
    // Resubscribed once the card is shown, so the rows it rendered are observed.
  }, [article, active, shown])
}
