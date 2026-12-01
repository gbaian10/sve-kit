import { useEffect, useState, useSyncExternalStore } from "react"
import { flushSync } from "react-dom"

import { PRICE_REQUEST_MS, readPriceFile } from "../data/prices"
import { decodeIndex, type PriceIndex } from "./data"
import { INDEX_KEY } from "./paths"

const POLL_MS = 5 * 60_000
const DISPLAY_MS = 10 * 60_000
const CLOCK_CHECK_MS = 1_000

interface ClockReading {
  readonly wall: number
  readonly monotonic: number
}

function readClock(): ClockReading {
  return { wall: Date.now(), monotonic: performance.now() }
}

function elapsedSince(start: ClockReading): number {
  // The wall clock includes sleep, while the monotonic clock keeps moving after a wall-clock correction.
  return Math.max(Date.now() - start.wall, performance.now() - start.monotonic)
}

interface Status {
  readonly index: PriceIndex | undefined
  readonly now: number
  readonly unavailable: boolean
  readonly interrupted: boolean
}

const LOADING: Status = { index: undefined, now: 0, unavailable: false, interrupted: false }

const EXPIRED: Status = { ...LOADING, unavailable: true }

function createIndexStore() {
  let status = LOADING
  let lastSuccess: ClockReading | undefined
  let expired = false
  const listeners = new Set<() => void>()
  return {
    get: () => {
      if (lastSuccess !== undefined && elapsedSince(lastSuccess) >= DISPLAY_MS) expired = true
      return expired ? EXPIRED : status
    },
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    publish(next: Status, success: ClockReading | undefined) {
      // A clock correction cannot restore a display that already expired.
      if (success !== lastSuccess) expired = false
      status = next
      lastSuccess = success
      for (const listener of listeners) listener()
    },
  }
}

export function usePriceIndex() {
  const [store] = useState(createIndexStore)
  const [attempt, retry] = useState(0)

  useEffect(() => {
    let current: PriceIndex | undefined
    let lastSuccess: ClockReading | undefined
    let interrupted = false
    let disposed = false
    let active:
      { readonly controller: AbortController; readonly startedAt: ClockReading } | undefined
    let expiration: ReturnType<typeof setTimeout> | undefined

    const publish = () => {
      const now = Date.now()
      store.publish(
        {
          index: current,
          now,
          unavailable: current === undefined && interrupted,
          interrupted,
        },
        lastSuccess,
      )
    }

    // Timers stop during sleep and can also fire before the deadline.
    const watchDeadline = () => {
      clearTimeout(expiration)
      if (lastSuccess === undefined) return
      const left = DISPLAY_MS - elapsedSince(lastSuccess)
      if (left <= 0) publish()
      else expiration = setTimeout(watchDeadline, Math.min(left, CLOCK_CHECK_MS))
    }

    const revalidate = () => {
      if (active !== undefined) {
        if (elapsedSince(active.startedAt) < PRICE_REQUEST_MS) return
        active.controller.abort()
      }
      const request = { controller: new AbortController(), startedAt: readClock() }
      active = request
      void readPriceFile(INDEX_KEY, request.controller.signal)
        .then(decodeIndex)
        .then((index) => {
          // AbortSignal.timeout pauses while the page is frozen, so a reply may predate the freeze.
          if (elapsedSince(request.startedAt) > PRICE_REQUEST_MS)
            throw new Error("Late price index")
          return index
        })
        .then(
          (index) => {
            if (disposed || active !== request) return
            active = undefined
            current = index
            interrupted = false
            lastSuccess = readClock()
            publish()
            watchDeadline()
          },
          () => {
            if (disposed || active !== request) return
            active = undefined
            interrupted = true
            publish()
          },
        )
    }
    const resume = () => {
      if (document.visibilityState !== "visible") return
      // Background timers may be suspended, so forget an expired display before revalidating.
      flushSync(publish)
      revalidate()
    }

    revalidate()
    const poll = setInterval(() => {
      publish()
      if (document.visibilityState === "visible") revalidate()
    }, POLL_MS)
    document.addEventListener("visibilitychange", resume)
    window.addEventListener("pageshow", resume)
    return () => {
      disposed = true
      active?.controller.abort()
      clearTimeout(expiration)
      clearInterval(poll)
      document.removeEventListener("visibilitychange", resume)
      window.removeEventListener("pageshow", resume)
    }
  }, [attempt, store])

  const status = useSyncExternalStore(store.subscribe, store.get, store.get)
  return {
    ...status,
    retry: () => {
      retry((value) => value + 1)
    },
  }
}
