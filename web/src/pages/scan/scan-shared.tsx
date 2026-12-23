import { Package } from "lucide-react"
import type { ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import { CardImage } from "../../components/card/CardImage"
import { CLASS_ICON } from "../../components/card/classIcons"
import { cn } from "../../components/ui/cn"
import type { ImageIndex } from "../../data"
import { SCAN_PARTS } from "../../data/scan"
import { classStyle } from "../../domain/classes"
import { NEUTRAL_CLASS } from "../../domain/query/model"
import { megabytes, type ScanReadiness, type ScanResult, useScanClasses } from "./scan-hooks"

/** The camera screen's class picker: a column of icons along the left edge of the picture. */
export function ClassColumn({
  picked,
  onToggle,
}: {
  readonly picked: readonly string[]
  readonly onToggle: (code: string) => void
}) {
  const { t } = useTranslation()
  const classes = useScanClasses()
  if (!classes) return null
  return (
    <div role="group" aria-label={t("search.classes")} className="flex flex-col">
      {classes.map((item) => {
        const on = picked.includes(item.code)
        return (
          <button
            key={item.code}
            type="button"
            aria-pressed={on}
            aria-label={item.label}
            title={item.label}
            onClick={() => {
              onToggle(item.code)
            }}
            // A 44px target around the 36px icon (design §9 touch size).
            className="flex size-11 items-center justify-center"
          >
            <span
              className={cn(
                "flex size-9 items-center justify-center rounded-full backdrop-blur transition",
                on ? "bg-camera-chip-on ring-2 ring-camera-text" : "bg-camera-chip",
                picked.length > 0 && !on && "opacity-60 grayscale",
              )}
            >
              <img
                src={CLASS_ICON[classStyle(item.code === NEUTRAL_CLASS ? null : item.code)]}
                alt=""
                className="size-5.5 object-contain"
              />
            </span>
          </button>
        )
      })}
    </div>
  )
}

function ModeTab({
  to,
  on,
  label,
}: {
  readonly to: string
  readonly on: boolean
  readonly label: string
}) {
  return on ? (
    <span
      aria-current="page"
      className="rounded-pill bg-surface-1 px-3.5 py-1.5 font-semibold text-text-1 shadow-sm"
    >
      {label}
    </span>
  ) : (
    // The pill is 30px tall; the invisible band above and below makes a 44px target.
    <Link
      to={to}
      replace
      className="relative rounded-pill px-3.5 py-1.5 text-text-2 before:absolute before:inset-x-0 before:-inset-y-2 before:content-[''] hover:text-text-1"
    >
      {label}
    </Link>
  )
}

/** Above the camera or photo on both screens: the mode switch, an optional control, the models link. */
export function ScanModeTabs({
  mode,
  start,
}: {
  readonly mode: "single" | "deck"
  readonly start?: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <div className="relative mx-4 flex h-9 shrink-0 items-center justify-center lg:mx-0">
      <nav
        aria-label={t("scan.modeSwitch")}
        className="flex rounded-pill bg-surface-2 p-0.5 text-13 whitespace-nowrap"
      >
        <ModeTab to="/cards/scan" on={mode === "single"} label={t("scan.modeSingle")} />
        <ModeTab to="/cards/scan/deck" on={mode === "deck"} label={t("scan.modeDeck")} />
      </nav>
      {start !== undefined && <div className="absolute left-0">{start}</div>}
      <Link
        to="/cards/scan/models"
        className="absolute right-0 flex h-9 items-center gap-1 rounded-pill bg-surface-2 px-3 text-13 text-text-1 before:absolute before:inset-x-0 before:-inset-y-1 before:content-[''] hover:bg-surface-3"
      >
        <Package className="size-4" aria-hidden="true" /> {t("scan.models.link")}
      </Link>
    </div>
  )
}

export function Thumb({
  result,
  images,
  className,
}: {
  readonly result: ScanResult | undefined
  readonly images: ImageIndex | undefined
  readonly className: string
}) {
  if (result?.faceImage)
    return (
      <img
        src={result.faceImage}
        alt=""
        className={cn("aspect-[63/88] rounded-sm bg-surface-3 object-cover", className)}
      />
    )
  if (!result?.summary || !result.name)
    return (
      <span
        aria-hidden="true"
        className={cn("aspect-[63/88] rounded-sm bg-surface-3", className)}
      />
    )
  return (
    <CardImage
      summary={result.summary}
      name={result.name.primary}
      images={images}
      alt="redundant"
      size="small"
      className={className}
    />
  )
}

export function ModelProgress({
  progress,
  camera = false,
}: {
  readonly progress: ScanReadiness["progress"]
  readonly camera?: boolean
}) {
  const { t } = useTranslation()
  return (
    <div className={cn("flex flex-col gap-1.5", camera && "w-full max-w-64")}>
      {SCAN_PARTS.filter((part) => progress[part] !== undefined).map((part) => {
        const [got, total] = progress[part] ?? [0, 0]
        const pct = total ? Math.min(100, Math.round((got / total) * 100)) : 0
        return (
          <div key={part} className="flex flex-col gap-0.5">
            <div
              className={cn(
                "flex justify-between text-12",
                camera ? "text-camera-text-2" : "text-text-2",
              )}
            >
              <span>{t(`scan.models.${part}.name`)}</span>
              <span className="tabular-nums">
                {t("scan.single.progress", { got: megabytes(got), total: megabytes(total) })}
              </span>
            </div>
            <div
              role="progressbar"
              aria-label={t(`scan.models.${part}.name`)}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={pct}
              className={cn(
                "h-1.5 overflow-hidden rounded-pill",
                camera ? "bg-camera-track" : "bg-surface-3",
              )}
            >
              <div
                className={cn("h-full transition-[width]", camera ? "bg-camera-text" : "bg-accent")}
                style={{ width: `${String(pct)}%` }}
              />
            </div>
          </div>
        )
      })}
    </div>
  )
}
