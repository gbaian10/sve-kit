import { type Dispatch, type SetStateAction, useState } from "react"

import { cn } from "../components/ui/cn"
import { chartPrices } from "./compare"
import { usePriceCopy } from "./copy"
import { type PriceSeries, shopEntry, type Shops } from "./data"

const COLORS = [
  "--info",
  "--success",
  "--warning",
  "--danger",
  "--accent",
  "--text-2",
  "--text-3",
  "--border-strong",
]
const DASHES = [undefined, "4 2", "1 2", "6 2 1 2"]
const WIDTH = 500
const HEIGHT = 160
const PAD = 8

function segments(
  values: readonly (number | null)[],
  x: (i: number) => number,
  y: (n: number) => number,
) {
  let path = ""
  let gap = true
  const points = values.flatMap((value, index) => {
    if (value === null) {
      gap = true
      return []
    }
    const px = x(index)
    const py = y(value)
    path += (gap ? "M" : "L") + String(px) + "," + String(py)
    gap = false
    return values[index - 1] == null && values[index + 1] == null ? [{ index, px, py }] : []
  })
  return { path, points }
}

export function PriceChart({
  days,
  shops,
  series,
  condition,
  allowed,
  hidden,
  setHidden,
}: {
  readonly days: readonly string[]
  readonly shops: Shops
  readonly series: readonly PriceSeries[]
  readonly condition: string
  readonly allowed: readonly string[]
  readonly hidden: ReadonlySet<string>
  readonly setHidden: Dispatch<SetStateAction<ReadonlySet<string>>>
}) {
  const { t, yen } = usePriceCopy()
  const [hover, setHover] = useState<number | null>(null)
  const candidates = allowed.filter((shop) =>
    series.some(
      (line) => line.shop === shop && line.variant === "" && line.condition_group === condition,
    ),
  )
  const colors = new Map(
    candidates.map((shop, i) => [shop, "var(" + (COLORS[i % COLORS.length] ?? "--text-2") + ")"]),
  )
  const visible = new Set(candidates.filter((shop) => !hidden.has(shop)))
  const chart = chartPrices(series, days, condition, visible)
  const values = chart.traces.flatMap(({ values }) => values.filter((value) => value !== null))
  const rawMin = Math.min(...values)
  const rawMax = Math.max(...values)
  const step = Math.max(1, Math.ceil((rawMax - rawMin) / 3))
  const min = Math.max(0, rawMin - (rawMin === rawMax ? step : 0))
  const max = Math.max(rawMax, min + 3 * step)
  const x = (index: number) => PAD + (index / (days.length - 1)) * (WIDTH - 2 * PAD)
  const y = (value: number) => PAD + (1 - (value - min) / (max - min)) * (HEIGHT - 2 * PAD)
  const focus = hover === null ? undefined : Math.min(hover, days.length - 1)
  const counts = new Map<string, number>()
  const lines = [
    ...chart.traces.map(({ id, shop, native, values }) => {
      const count = counts.get(shop) ?? 0
      counts.set(shop, count + 1)
      const name = shopEntry(shops, shop)?.name ?? shop
      return {
        id,
        label: native ? name + " · " + native : name,
        values,
        color: colors.get(shop),
        dash: DASHES[count % DASHES.length],
        width: 1.25,
      }
    }),
    {
      id: "",
      label: t.lowest,
      values: chart.lowest,
      color: "var(--text-1)",
      dash: undefined,
      width: 2.8,
    },
  ]

  return (
    <figure className="min-w-0">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-1.5">
        <figcaption className="text-12 text-text-3">
          {t.history} · {t.currency} · {t.timezone}
        </figcaption>
        <div className="flex flex-wrap gap-1">
          {candidates.map((id) => (
            <button
              key={id}
              type="button"
              aria-pressed={visible.has(id)}
              onClick={() => {
                setHidden((current) => {
                  const next = new Set(current)
                  if (next.has(id)) next.delete(id)
                  else next.add(id)
                  return next
                })
              }}
              className={cn(
                "inline-flex min-h-8 items-center gap-1.5 rounded-pill border border-border px-2 text-12 hover:bg-surface-2",
                !visible.has(id) && "text-text-3 line-through",
              )}
            >
              <svg aria-hidden="true" className="size-2" viewBox="0 0 8 8">
                <circle cx="4" cy="4" r="4" fill={colors.get(id)} />
              </svg>
              {shopEntry(shops, id)?.name}
            </button>
          ))}
        </div>
      </div>
      {values.length === 0 ? (
        <p className="py-8 text-center text-13 text-text-3">{t.missingHistory}</p>
      ) : (
        <div className="relative">
          <div className="grid grid-cols-[auto_minmax(0,1fr)]">
            <div
              aria-hidden="true"
              className="flex flex-col justify-between py-1 text-right text-12 text-text-3"
            >
              {[max, Math.round((max + min) / 2), min].map((value) => (
                <span key={value}>{yen(value)}</span>
              ))}
            </div>
            <svg
              role="img"
              aria-label={t.history + " · " + t.timezone}
              className="h-40 w-full"
              viewBox={"0 0 " + String(WIDTH) + " " + String(HEIGHT)}
              preserveAspectRatio="none"
              onPointerMove={(event) => {
                const box = event.currentTarget.getBoundingClientRect()
                const px = ((event.clientX - box.left) / box.width) * WIDTH
                setHover(
                  Math.max(
                    0,
                    Math.min(
                      days.length - 1,
                      Math.round(((px - PAD) / (WIDTH - 2 * PAD)) * (days.length - 1)),
                    ),
                  ),
                )
              }}
              onPointerLeave={() => {
                setHover(null)
              }}
            >
              {[PAD, HEIGHT / 2, HEIGHT - PAD].map((line) => (
                <line
                  key={line}
                  x1={PAD}
                  x2={WIDTH - PAD}
                  y1={line}
                  y2={line}
                  className="stroke-border"
                />
              ))}
              {lines.map(({ id, values, color, dash, width }) => {
                const line = segments(values, x, y)
                return (
                  <g key={id} stroke={color} fill={color}>
                    <path
                      d={line.path}
                      fill="none"
                      strokeWidth={width}
                      strokeDasharray={dash}
                      vectorEffect="non-scaling-stroke"
                    />
                    {line.points.map(({ index, px, py }) => (
                      <circle key={index} cx={px} cy={py} r={width} />
                    ))}
                  </g>
                )
              })}
              {focus !== undefined && (
                <line
                  x1={x(focus)}
                  x2={x(focus)}
                  y1={PAD}
                  y2={HEIGHT - PAD}
                  strokeDasharray="3 3"
                  className="stroke-text-3"
                />
              )}
            </svg>
          </div>
          <div aria-hidden="true" className="flex justify-between text-12 text-text-3">
            <span>{days[0]}</span>
            <span>{days.at(-1)}</span>
          </div>
          {focus !== undefined && (
            <div
              aria-hidden="true"
              className={cn(
                "pointer-events-none absolute top-2 z-10 max-w-[85%] min-w-36 rounded-control border border-border bg-surface-1 p-2 text-12 shadow-lg",
                focus > days.length / 2 ? "left-8" : "right-2",
              )}
            >
              <div className="mb-1 text-text-3">
                {days[focus]} · {t.timezone}
              </div>
              {[...lines].reverse().map(({ id, label, values, color, dash }) => (
                <div key={id} className="flex justify-between gap-3">
                  <span className="inline-flex min-w-0 items-center gap-1.5">
                    <svg aria-hidden="true" className="h-2 w-4 shrink-0" viewBox="0 0 16 8">
                      <line
                        x1="0"
                        x2="16"
                        y1="4"
                        y2="4"
                        stroke={color}
                        strokeWidth="2"
                        strokeDasharray={dash}
                      />
                    </svg>
                    <span className="wrap-anywhere">{label}</span>
                  </span>
                  <span className="shrink-0 tabular-nums">
                    {values[focus] == null ? "—" : yen(values[focus])}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </figure>
  )
}
