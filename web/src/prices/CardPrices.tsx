import { ArrowDownToLine, ArrowUpToLine, ChevronDown } from "lucide-react"
import {
  type Dispatch,
  type SetStateAction,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react"

import { Button } from "../components/ui/Button"
import { Chip } from "../components/ui/Chip"
import { cn } from "../components/ui/cn"
import { Segmented } from "../components/ui/Segmented"
import {
  conditionGroups,
  historyMonths,
  japanDays,
  lowestOffer,
  nextOfferStaleAt,
  shownShops,
} from "./compare"
import { conditionLabel, usePriceCopy } from "./copy"
import { shopEntry } from "./data"
import { type PricePosition, setPricePrefs, usePricePrefs } from "./prefs"
import { PriceChart } from "./PriceChart"
import { PriceOffers, ShopLink } from "./PriceOffers"
import { resultOf, usePriceFiles } from "./usePriceFiles"
import { usePriceIndex } from "./usePriceIndex"

interface CardPricesProps {
  readonly cardId: string
  readonly family: string
  readonly intId: number
  readonly catalogVersion: string | undefined
  readonly position: PricePosition
  readonly pending?: boolean
  readonly onHeightReleased?: () => void
}

export function CardPrices(props: CardPricesProps) {
  const prefs = usePricePrefs()
  if (!prefs.enabled || prefs.position !== props.position) return null
  return <VisiblePrices key={props.cardId} {...props} />
}

const RANGES = ["30", "90", "180"] as const

/** How the reader set the panel up; another printing of the same card opens the same way. */
interface PanelView {
  readonly expanded: boolean
  readonly range: (typeof RANGES)[number]
  readonly condition: string
  // A new generation remounts the chart while its latest file loads; the legend choice must outlive it.
  readonly hiddenLines: ReadonlySet<string>
}

function VisiblePrices(props: CardPricesProps) {
  const { pending = false, onHeightReleased } = props
  const [seen, setSeen] = useState(false)
  const [view, setView] = useState<PanelView>(() => ({
    expanded: false,
    range: "30",
    condition: "a",
    hiddenLines: new Set(),
  }))
  const anchor = useRef<HTMLElement>(null)
  const height = useRef(0)
  // Another printing's panel starts with a loading line shorter than the panel it replaces; the
  // block keeps the last height until the prices are in, so the card does not move under the reader.
  const holding = useRef(false)
  const hold = useCallback(
    (held: boolean) => {
      const section = anchor.current
      if (!section || holding.current === held) return
      holding.current = held
      if (held) section.style.minHeight = `${String(height.current)}px`
      else {
        section.style.removeProperty("min-height")
        // The scroll frame can realign before the browser reports a resize.
        onHeightReleased?.()
        height.current = section.getBoundingClientRect().height
      }
    },
    [onHeightReleased],
  )
  const id = useId()
  const { t } = usePriceCopy()
  useEffect(() => {
    if (seen || anchor.current === null || typeof IntersectionObserver === "undefined") return
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) setSeen(true)
    })
    observer.observe(anchor.current)
    return () => {
      observer.disconnect()
    }
  }, [seen])
  useLayoutEffect(() => {
    const section = anchor.current
    if (!section || !seen) return
    // Cancelling the old panel's requests must not shrink the card under the reader either.
    if (pending) {
      hold(true)
      return
    }
    const measure = () => {
      if (!holding.current) height.current = section.getBoundingClientRect().height
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(section)
    return () => {
      observer.disconnect()
    }
  }, [seen, pending, hold])
  return (
    <section
      ref={anchor}
      aria-labelledby={id}
      className={props.position === "above" ? "mb-4" : "mt-6"}
    >
      <h3 id={id} className="mb-1.5 text-13 font-semibold text-text-3">
        {t.title}
      </h3>
      {/* Another printing gets a fresh panel, but the block stays open: shrinking it back to
          its heading would move the card while the next printing's prices load. */}
      {seen && !pending && (
        <PricePanel
          key={`${props.family}/${String(props.intId)}`}
          {...props}
          view={view}
          setView={setView}
          onLoading={hold}
        />
      )}
    </section>
  )
}

const MAX_TIMER_MS = 2_147_483_647

function PanelStatus({
  message,
  retry,
}: {
  readonly message: string
  readonly retry?: () => void
}) {
  const { t } = usePriceCopy()
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-card border border-border bg-surface-1 px-3 py-2 text-13">
      <p role="status" className="text-text-2">
        {message}
      </p>
      {retry && (
        <Button size="sm" onClick={retry}>
          {t.retry}
        </Button>
      )}
    </div>
  )
}

function PricePanel({
  family,
  intId,
  catalogVersion,
  position,
  view,
  setView,
  onLoading,
}: CardPricesProps & {
  readonly view: PanelView
  readonly setView: Dispatch<SetStateAction<PanelView>>
  readonly onLoading: (loading: boolean) => void
}) {
  const { t, yen, confirmedAgo } = usePriceCopy()
  const prefs = usePricePrefs()
  const status = usePriceIndex()
  const { index, now, refreshClock } = status
  const { expanded, range, condition, hiddenLines } = view
  const update = (change: Partial<PanelView>) => {
    setView((current) => ({ ...current, ...change }))
  }
  const details = useId()
  const summary = useId()

  const familyFiles =
    index && Object.hasOwn(index.families, family) ? index.families[family] : undefined
  const latestKey = familyFiles?.latest
  const shopsKey = index?.shops
  const days = useMemo(() => japanDays(now, Number(range)), [now, range])
  const months = useMemo(() => historyMonths(days), [days])
  const historyKeys = months.flatMap((month) => familyFiles?.history[month] ?? [])
  const requested =
    familyFiles === undefined
      ? []
      : [
          ...(shopsKey === undefined ? [] : [shopsKey]),
          ...(latestKey ? [latestKey] : []),
          ...(expanded ? historyKeys : []),
        ]
  const references = [...requested, ...Object.values(familyFiles?.history ?? {})]
  const resources = usePriceFiles(requested, references, status)
  const latest = resultOf(resources.files, latestKey, "latest")
  const shops = resultOf(resources.files, familyFiles === undefined ? undefined : shopsKey, "shops")
  const history = historyKeys.map((key) => resultOf(resources.files, key, "history"))
  const directory = shops.value
  const printingId = String(intId)
  const printing = latest.value?.printings[printingId]
  const allowed =
    index !== undefined && directory !== undefined
      ? shownShops(index, directory).filter((id) => !prefs.hiddenShops.includes(id))
      : []
  const offers = (printing?.offers ?? []).filter((row) => allowed.includes(row.shop))
  const nextStaleAt = nextOfferStaleAt(offers, now, index)
  useEffect(() => {
    if (!Number.isFinite(nextStaleAt)) return
    let timer: ReturnType<typeof setTimeout> | undefined
    const check = () => {
      const left = nextStaleAt - Date.now()
      if (left <= 0) refreshClock()
      else timer = setTimeout(check, Math.min(left, MAX_TIMER_MS))
    }
    check()
    return () => {
      clearTimeout(timer)
    }
  }, [nextStaleAt, refreshClock])

  const historyLoading = expanded && history.some((file) => file.loading)
  const loading =
    !status.unavailable &&
    (index === undefined ||
      (familyFiles !== undefined &&
        !latest.failed &&
        !shops.failed &&
        (latest.loading === true || directory === undefined || historyLoading)))
  useLayoutEffect(() => {
    onLoading(loading)
  }, [loading, onLoading])

  if (status.unavailable) return <PanelStatus message={t.unavailable} retry={resources.retry} />
  if (index === undefined) return <PanelStatus message={t.loading} />
  if (familyFiles === undefined) return <PanelStatus message={t.noData} />
  if (latest.failed || shops.failed)
    return <PanelStatus message={t.unavailable} retry={resources.retry} />
  if (latest.loading || directory === undefined) return <PanelStatus message={t.loading} />

  const cardNo = printing?.card_no ?? ""
  const series = history
    .flatMap((file) => file.value?.printings[printingId] ?? [])
    .filter((line) => allowed.includes(line.shop))
  const groups = conditionGroups(offers, series)
  const selected = groups.includes(condition) ? condition : (groups[0] ?? "a")
  const best = lowestOffer(offers, selected, now, index)
  const bestShop = best === undefined ? undefined : shopEntry(directory, best.shop)
  const selectedOffers = offers.filter((offer) => offer.condition_group === selected)
  const ordinary = selectedOffers.filter((offer) => offer.variant === "")
  const other = selectedOffers.filter(
    (offer) => offer.variant !== "" && offer.variant !== undefined,
  )
  const hasHistory = historyKeys.length > 0 || Object.keys(familyFiles.history).length > 0
  const priceMessage = printing === undefined && series.length === 0 ? t.noData : t.noOffer
  const catalogNote = t.catalog.replace("{version}", index.catalog_data_version)
  const changePosition = position === "afterLinks" ? "above" : "afterLinks"

  return (
    <div className="rounded-card border border-border bg-surface-1">
      <div className="flex items-center gap-2 px-3 py-2">
        <button
          type="button"
          aria-expanded={expanded}
          aria-controls={details}
          aria-label={expanded ? t.collapse : t.expand}
          aria-describedby={summary}
          onClick={() => {
            update({ expanded: !expanded })
          }}
          className="flex min-h-9 min-w-0 flex-1 items-center gap-x-2 text-left"
        >
          <span
            id={summary}
            className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 wrap-anywhere"
          >
            <span className="text-12 text-text-3">
              {t.lowest} · {conditionLabel(selected, t)}
            </span>
            {best?.price != null && bestShop ? (
              <>
                <span className="text-18 font-semibold tabular-nums">{yen(best.price)}</span>
                <span className="text-13 text-text-2">{bestShop.name}</span>
                {best.confirmed_at && (
                  <time dateTime={best.confirmed_at} className="text-12 text-text-3">
                    {confirmedAgo(best.confirmed_at, now)}
                  </time>
                )}
              </>
            ) : (
              <span className="text-13 text-text-3">{priceMessage}</span>
            )}
          </span>
          <ChevronDown
            aria-hidden="true"
            className={cn("ml-auto size-4 shrink-0 text-text-3", expanded && "rotate-180")}
          />
        </button>
        {best && bestShop && (
          <span className="shrink-0 whitespace-nowrap empty:hidden">
            <ShopLink offer={best} shop={bestShop} cardNo={cardNo} />
          </span>
        )}
        <Button
          size="icon"
          variant="ghost"
          aria-label={t[changePosition]}
          title={t[changePosition]}
          className="size-9"
          onClick={() => {
            setPricePrefs({ position: changePosition })
          }}
        >
          {position === "afterLinks" ? (
            <ArrowUpToLine aria-hidden="true" className="size-4" />
          ) : (
            <ArrowDownToLine aria-hidden="true" className="size-4" />
          )}
        </Button>
      </div>
      {status.interrupted && (
        <p role="status" className="px-3 pb-2 text-12 text-warning">
          {t.interrupted}
        </p>
      )}
      {catalogVersion !== index.catalog_data_version && (
        <p className="px-3 pb-2 text-12 text-text-3">{catalogNote}</p>
      )}
      <div id={details} hidden={!expanded}>
        {expanded && (
          <div className="space-y-3 border-t border-border px-3 py-3">
            {groups.length > 0 && (
              <div
                role="group"
                aria-label={t.conditions}
                className="flex flex-wrap items-center gap-x-2 gap-y-3"
              >
                <span aria-hidden="true" className="text-13 text-text-2">
                  {t.conditions}
                </span>
                {groups.map((id) => (
                  <Chip
                    key={id}
                    selected={id === selected}
                    onClick={() => {
                      update({ condition: id })
                    }}
                  >
                    {conditionLabel(id, t)}
                  </Chip>
                ))}
              </div>
            )}
            {hasHistory && (
              <Segmented
                size="sm"
                label={t.range}
                options={RANGES.map((value) => ({
                  value,
                  label: t.days.replace("{days}", value),
                }))}
                value={range}
                onChange={(value) => {
                  update({ range: value })
                }}
              />
            )}
            {historyLoading && (
              <p role="status" className="text-13 text-text-3">
                {t.loading}
              </p>
            )}
            {history.some((file) => file.failed) && (
              <PanelStatus message={t.unavailable} retry={resources.retry} />
            )}
            {hasHistory && (
              <PriceChart
                days={days}
                series={series}
                shops={directory}
                allowed={allowed}
                condition={selected}
                hidden={hiddenLines}
                setHidden={(lines) => {
                  setView((current) => ({
                    ...current,
                    hiddenLines: typeof lines === "function" ? lines(current.hiddenLines) : lines,
                  }))
                }}
              />
            )}
            {ordinary.length > 0 && (
              <PriceOffers
                offers={ordinary}
                shops={directory}
                index={index}
                now={now}
                cardNo={cardNo}
              />
            )}
            {other.length > 0 && (
              <details className="border-t border-border pt-2">
                <summary className="cursor-pointer py-1 text-13 font-semibold">{t.other}</summary>
                <PriceOffers
                  offers={other}
                  shops={directory}
                  index={index}
                  now={now}
                  cardNo={cardNo}
                  variants
                />
              </details>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
