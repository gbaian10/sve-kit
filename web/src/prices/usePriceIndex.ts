import { useEffect, useRef, useState, useSyncExternalStore } from "react"
import { flushSync } from "react-dom"

import {
  type ClockReading,
  elapsedSince,
  PRICE_REQUEST_MS,
  readClock,
  readPriceFile,
} from "../data/prices"
import { decodeIndex, type PriceIndex } from "./data"
import { INDEX_KEY } from "./paths"

const POLL_MS = 5 * 60_000
const DISPLAY_MS = 10 * 60_000
const CLOCK_CHECK_MS = 1_000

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
  const notify = () => {
    for (const listener of listeners) listener()
  }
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
      notify()
    },
    refreshClock: () => {
      status = { ...status, now: Date.now() }
      notify()
    },
  }
}

export function usePriceIndex() {
  const [store] = useState(createIndexStore)
  const retryRequest = useRef<() => void>(undefined)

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

    const revalidate = (force = false) => {
      if (active !== undefined) {
        if (!force && elapsedSince(active.startedAt) < PRICE_REQUEST_MS) return
        active.controller.abort()
      }
      const request = { controller: new AbortController(), startedAt: readClock() }
      active = request
      void readPriceFile(INDEX_KEY, request.controller.signal, decodeIndex).then(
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

    retryRequest.current = () => {
      revalidate(true)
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
      retryRequest.current = undefined
      active?.controller.abort()
      clearTimeout(expiration)
      clearInterval(poll)
      document.removeEventListener("visibilitychange", resume)
      window.removeEventListener("pageshow", resume)
    }
  }, [store])

  const status = useSyncExternalStore(store.subscribe, store.get, store.get)
  return {
    ...status,
    refreshClock: store.refreshClock,
    retry: () => {
      retryRequest.current?.()
    },
  }
}
