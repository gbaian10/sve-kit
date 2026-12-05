import { Check, ChevronLeft, Download, RefreshCw, Trash2 } from "lucide-react"
import { type ReactNode, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import { useRouteEdition } from "../../app/snapshot"
import { Button } from "../../components/ui/Button"
import { cn } from "../../components/ui/cn"
import { Notice } from "../../components/ui/Notice"
import { rovingRadioKeyDown } from "../../components/ui/useRovingRadio"
import {
  appScanModels,
  SCAN_PARTS,
  type ScanModelsStatus,
  type ScanModelStore,
  type ScanPart,
  scanPartsFor,
  type ScanPartStatus,
  selectScanRecognizer,
} from "../../data/scan"
import { SCAN_RECOGNIZERS, type ScanRecognizer } from "../../domain/scan/manifest"
import { prefsStore, usePrefs } from "../../settings"
import { type ScanDownloadRun, scanDownloadsFor, useScanDownloads } from "./downloads"
import { closeScanEngine } from "./engine"
import { megabytes, useScanModelStatus } from "./scan-hooks"
import { ScanWebGpuGate } from "./ScanWebGpuGate"

const SHARED_PARTS = ["runtime-webgpu", "det"] as const
const VERSION_PREFIX = {
  det: "det-",
  rec: "rec-",
  "rec-small": "rec-s",
} as const

export interface ScanModelsPageProps {
  readonly store?: ScanModelStore
}

/** What the card scanner keeps on this device: each part downloads, updates and deletes on its own. */
export function ScanModelsPage({ store = appScanModels }: ScanModelsPageProps) {
  return (
    <ScanWebGpuGate frame={(status) => <ScanModelsFrame>{status}</ScanModelsFrame>}>
      <ScanModelsPageContent store={store} />
    </ScanWebGpuGate>
  )
}

function ScanModelsFrame({ children }: { readonly children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <div className="mx-auto flex w-full max-w-2xl flex-col gap-4 pt-4 pb-6">
      <Link
        to="/cards/scan"
        className="flex items-center gap-1 self-start text-14 text-text-2 hover:text-text-1"
      >
        <ChevronLeft className="size-4" aria-hidden="true" /> {t("scan.models.back")}
      </Link>
      <div>
        <h1 className="text-24 font-bold">{t("scan.models.title")}</h1>
        <p className="mt-1 text-14 text-pretty text-text-2">{t("scan.models.intro")}</p>
      </div>
      {children}
    </div>
  )
}

function ScanModelsPageContent({ store }: { readonly store: ScanModelStore }) {
  const { t } = useTranslation()
  const downloads = scanDownloadsFor(store)
  const edition = useRouteEdition()
  const preferred = usePrefs().scanRecognizer
  const { runs, finished } = useScanDownloads(downloads)
  const [removing, setRemoving] = useState(false)
  const [changes, setChanges] = useState(0)

  const status = useScanModelStatus(store, edition, finished, changes)

  const busy = removing || SCAN_PARTS.some((part) => runs[part]?.state === "running")
  const recognizer = selectScanRecognizer(status, preferred)
  const activeParts = scanPartsFor(recognizer)
  const pending = status
    ? activeParts.filter(
        (part) => status.parts[part].state !== "ready" && status.parts[part].downloadable,
      )
    : []
  const neededBytes = status
    ? pending.reduce((total, part) => total + status.parts[part].missingBytes, 0)
    : 0
  const allReady =
    status !== null && activeParts.every((part) => status.parts[part].state === "ready")

  const select = (next: ScanRecognizer) => {
    if (next === recognizer) return
    prefsStore.set({ scanRecognizer: next })
    const part = status?.parts[next]
    if (part?.downloadable && part.state === "missing") void downloads.start([next], edition)
  }

  const selected = status?.parts[recognizer]
  const other = SCAN_RECOGNIZERS.find((part) => part !== recognizer)
  const otherStatus = other ? status?.parts[other] : undefined
  const editionLabel = t(`options.edition.${edition}`)

  const remove = async (parts: "all" | ScanPart) => {
    setRemoving(true)
    try {
      if (parts === "all") await store.removeAll()
      else await store.remove(parts)
      closeScanEngine(parts === "all" ? undefined : parts)
    } finally {
      setRemoving(false)
      setChanges((n) => n + 1)
    }
  }

  return (
    <ScanModelsFrame>
      {status && status.manifest !== "ok" && (
        <Notice
          tone={status.manifest === "offline" ? "info" : "warning"}
          role={status.manifest === "offline" ? "status" : "alert"}
          actions={
            status.manifest === "unsupported" ? (
              <Button
                size="sm"
                onClick={() => {
                  window.location.reload()
                }}
              >
                <RefreshCw className="size-4" aria-hidden="true" /> {t("scan.models.list.reload")}
              </Button>
            ) : undefined
          }
        >
          {t(`scan.models.list.${status.manifest}`)}
        </Notice>
      )}

      <div className="flex flex-wrap items-center gap-3 rounded-button border border-border bg-surface-1 p-3">
        <div className="min-w-0 flex-1 basis-24 text-13">
          <p className="font-semibold text-text-1">
            {status === null
              ? "…"
              : allReady
                ? t("scan.models.allReady")
                : pending.length > 0
                  ? t("scan.models.needed", { mb: megabytes(neededBytes) })
                  : t("scan.models.unavailable")}
          </p>
          {status && (
            <p className="text-text-3">
              {t("scan.models.stored", { mb: megabytes(status.storedBytes) })}
            </p>
          )}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="primary"
            disabled={busy || pending.length === 0}
            onClick={() => void downloads.start(pending, edition)}
          >
            <Download className="size-4" aria-hidden="true" /> {t("scan.models.downloadAll")}
          </Button>
          <Button
            size="sm"
            variant="danger"
            disabled={busy || !status || status.storedBytes === 0}
            onClick={() => void remove("all")}
          >
            <Trash2 className="size-4" aria-hidden="true" /> {t("scan.models.removeAll")}
          </Button>
        </div>
      </div>

      <ul className="flex flex-col gap-3">
        {SHARED_PARTS.map((part) => (
          <PartRow
            key={part}
            part={part}
            status={status?.parts[part]}
            run={runs[part]}
            busy={busy}
            edition={editionLabel}
            onDownload={() => void downloads.start([part], edition)}
            onRemove={() => void remove(part)}
          />
        ))}
        <PartRow
          part={recognizer}
          status={selected}
          run={runs[recognizer]}
          busy={busy}
          edition={editionLabel}
          unpublished={
            status?.manifest === "ok" &&
            status.recognizers.includes(recognizer) &&
            !selected?.downloadable
          }
          chooser={
            status && status.recognizers.length > 0 ? (
              <RecognizerChooser
                selected={recognizer}
                status={status}
                runs={runs}
                busy={busy}
                onSelect={select}
              />
            ) : null
          }
          extra={
            other && otherStatus?.installed ? (
              <div className="flex flex-wrap items-center justify-between gap-x-2 text-12 text-text-3">
                <span>{t("scan.models.rec.other", { model: t(`scan.models.${other}.name`) })}</span>
                <div className="flex gap-2">
                  {otherStatus.state === "update" && (
                    <Button
                      size="sm"
                      disabled={busy}
                      onClick={() => void downloads.start([other], edition)}
                    >
                      <Download className="size-4" aria-hidden="true" />
                      {t("scan.models.update")}
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="ghost"
                    className="text-danger"
                    disabled={busy}
                    aria-label={t("scan.models.rec.removeOther", {
                      model: t(`scan.models.${other}.name`),
                    })}
                    onClick={() => void remove(other)}
                  >
                    <Trash2 className="size-4" aria-hidden="true" />
                    {t("scan.models.remove")}
                  </Button>
                </div>
              </div>
            ) : null
          }
          onDownload={() => void downloads.start([recognizer], edition)}
          onRemove={() => void remove(recognizer)}
        />
      </ul>
      <p className="text-12 text-text-3">{t("scan.models.footer")}</p>
    </ScanModelsFrame>
  )
}

function PartRow({
  part,
  status,
  run,
  busy,
  unpublished = false,
  edition,
  chooser,
  extra,
  onDownload,
  onRemove,
}: {
  readonly part: ScanPart
  readonly status: ScanPartStatus | undefined
  readonly run: ScanDownloadRun | undefined
  readonly busy: boolean
  readonly unpublished?: boolean
  readonly edition: string
  readonly chooser?: ReactNode
  readonly extra?: ReactNode
  readonly onDownload: () => void
  readonly onRemove: () => void
}) {
  const { t, i18n } = useTranslation()
  const running = run?.state === "running" ? run : undefined
  const pct = running
    ? Math.min(100, Math.round((running.got / Math.max(1, running.total)) * 100))
    : 0
  const state = status?.state
  const prefix = part === "runtime-webgpu" ? undefined : VERSION_PREFIX[part]
  const isRecognizer = part === "rec" || part === "rec-small"
  const titleId = `scan-part-${isRecognizer ? "rec" : part}`
  return (
    <li
      aria-labelledby={titleId}
      className="flex flex-col gap-2 rounded-button border border-border bg-surface-1 p-3"
    >
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p id={titleId} className="text-16 font-bold">
            {isRecognizer ? t("scan.models.rec.title") : t(`scan.models.${part}.name`)}
          </p>
          <p className="text-13 text-text-2">
            {isRecognizer ? t("scan.models.rec.intro") : t(`scan.models.${part}.desc`)}
          </p>
          {unpublished && (
            <p className="mt-0.5 text-12 text-text-3">
              {t("scan.models.rec.noIndex", { edition })}
            </p>
          )}
        </div>
        <span
          className={cn(
            "inline-flex shrink-0 items-center gap-1 rounded-pill px-2 py-0.5 text-12 font-semibold",
            running
              ? "bg-info-soft text-info"
              : state === "ready"
                ? "bg-success-soft text-success"
                : state === "update"
                  ? "bg-warning-soft text-warning"
                  : "bg-surface-2 text-text-3",
          )}
        >
          {state === "ready" && !running && <Check className="size-3.5" aria-hidden="true" />}
          {running
            ? t("scan.models.state.downloading", { pct })
            : state === undefined
              ? "…"
              : t(`scan.models.state.${state}`)}
        </span>
      </div>

      {chooser}
      {extra}

      {prefix !== undefined &&
        status?.version !== undefined &&
        (status.indexBytes !== undefined &&
        status.cards !== undefined &&
        status.dataVersion !== undefined ? (
          // The index updates on its own with new sets, so its size and data version show apart from the model.
          <dl className="grid grid-cols-[1fr_auto] gap-x-3 text-13 text-text-2">
            <dt>{t("scan.models.rec.model", { version: `${prefix}${String(status.version)}` })}</dt>
            <dd className="text-text-3 tabular-nums">
              {t("scan.models.size", { mb: megabytes(status.bytes - status.indexBytes) })}
            </dd>
            <dt>{t("scan.models.rec.indexName", { edition })}</dt>
            <dd className="text-text-3 tabular-nums">
              {t("scan.models.size", { mb: megabytes(status.indexBytes) })}
            </dd>
            <dd className="col-span-2 text-12 text-text-3">
              {t("scan.models.rec.index", {
                cards: status.cards.toLocaleString(i18n.language),
                dataVersion: status.dataVersion,
              })}
            </dd>
          </dl>
        ) : (
          <p className="text-13 text-text-2">
            {t("scan.models.version", { version: `${prefix}${String(status.version)}` })}
          </p>
        ))}

      {running && (
        <div
          role="progressbar"
          aria-label={t(`scan.models.${part}.name`)}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
          className="h-1.5 overflow-hidden rounded-pill bg-surface-3"
        >
          <div className="h-full bg-info transition-[width]" style={{ width: `${String(pct)}%` }} />
        </div>
      )}

      {run?.state === "failed" && (
        <Notice tone="danger" role="alert">
          {t(`scan.models.error.${run.error}`)}
        </Notice>
      )}

      <div className="flex items-center justify-between gap-2">
        <span className="text-13 text-text-3 tabular-nums">
          {status && status.bytes > 0 ? t("scan.models.size", { mb: megabytes(status.bytes) }) : ""}
        </span>
        <div className="flex gap-2">
          {status?.installed && (
            <Button
              size="sm"
              variant="ghost"
              className="text-danger"
              disabled={busy}
              onClick={onRemove}
            >
              <Trash2 className="size-4" aria-hidden="true" /> {t("scan.models.remove")}
            </Button>
          )}
          {state !== "ready" && !unpublished && (
            <Button size="sm" disabled={busy || !status?.downloadable} onClick={onDownload}>
              <Download className="size-4" aria-hidden="true" />{" "}
              {state === "update" ? t("scan.models.update") : t("scan.models.download")}
            </Button>
          )}
        </div>
      </div>
    </li>
  )
}

function RecognizerChooser({
  selected,
  status,
  runs,
  busy,
  onSelect,
}: {
  readonly selected: ScanRecognizer
  readonly status: ScanModelsStatus
  readonly runs: Partial<Readonly<Record<ScanPart, ScanDownloadRun>>>
  readonly busy: boolean
  readonly onSelect: (part: ScanRecognizer) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <div
      role="radiogroup"
      aria-label={t("scan.models.rec.title")}
      className={cn("grid gap-2", status.recognizers.length === 2 && "grid-cols-2")}
    >
      {status.recognizers.map((part) => {
        const checked = part === selected
        const { bytes, state, version } = status.parts[part]
        return (
          <button
            key={part}
            id={`${id}-${part}`}
            type="button"
            role="radio"
            aria-checked={checked}
            tabIndex={checked ? 0 : -1}
            disabled={busy}
            onKeyDown={(event) => {
              rovingRadioKeyDown(event, status.recognizers, selected, onSelect, id)
            }}
            onClick={() => {
              onSelect(part)
            }}
            className={cn(
              "flex min-w-0 flex-col items-start gap-0.5 rounded-button border p-2.5 text-left",
              checked
                ? "border-accent bg-accent-soft ring-1 ring-accent ring-inset"
                : "border-border bg-surface-2 hover:bg-surface-3",
            )}
          >
            <span className="flex items-center gap-1.5 text-14 font-bold">
              {checked && <Check className="size-4 shrink-0 text-accent" aria-hidden="true" />}
              {t(`scan.models.${part}.option`)}
            </span>
            <span className="text-12 text-text-2">{t(`scan.models.${part}.desc`)}</span>
            {bytes > 0 && (
              <span className="text-12 text-text-3 tabular-nums">
                {version !== undefined && `${VERSION_PREFIX[part]}${String(version)} · `}
                {t("scan.models.size", { mb: megabytes(bytes) })}
                {runs[part]?.state !== "running" && (
                  <>
                    {" · "}
                    <span className="whitespace-nowrap">{t(`scan.models.state.${state}`)}</span>
                  </>
                )}
              </span>
            )}
          </button>
        )
      })}
    </div>
  )
}
