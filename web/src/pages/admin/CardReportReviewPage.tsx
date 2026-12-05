/* eslint-disable i18next/no-literal-string -- The maintainer-only review page uses Traditional Chinese for static copy. */
import { useState } from "react"
import { useTranslation } from "react-i18next"
import {
  type FetcherWithComponents,
  Link as RouterLink,
  useFetcher,
  useLoaderData,
} from "react-router"

import { useThemeAttributes } from "../../app/theme-attributes"
import { Button } from "../../components/ui/Button"
import { cn } from "../../components/ui/cn"
import { Dialog } from "../../components/ui/Dialog"
import { Link } from "../../components/ui/Link"
import {
  ADMIN_REPORTS_PAGE,
  CARD_REPORT_REPOSITORY,
  REPORT_CONTACT_RETENTION_MS,
  REPORT_DAY_MS,
  REPORT_DESCRIPTION_LIMIT,
  REPORT_STATUSES,
  REPORT_TITLE_LIMIT,
  reportIssueTitle,
  type ReportStatus,
  type ReportType,
  type StoredCardReport,
} from "../../domain/card-report"
import { officialCardUrl, printingPath } from "../../domain/cardRoute"
import type { cardReportReviewAction, cardReportReviewLoader } from "./report-route"

const STATUS: Record<ReportStatus, string> = {
  pending: "待審",
  published: "已公開",
  discarded: "已丟掉",
}
const TYPE: Record<ReportType, string> = {
  data: "卡片資料",
  mapping: "日英對應",
  translation: "翻譯",
  rules: "規則／效果",
  other: "其他",
}
const REVIEW_ERRORS = [
  "invalid-draft",
  "already-processing",
  "issue-rejected",
  "publication-unconfirmed",
  "not-configured",
  "discarded-not-found",
  "discarded-count-changed",
] as const
const FIELD =
  "mt-1 block w-full rounded-control border border-border-strong bg-surface-1 px-3 py-2.5 text-16 text-text-1"

function issueUrl(issueNumber: number) {
  return `https://github.com/${CARD_REPORT_REPOSITORY}/issues/${String(issueNumber)}`
}

function queuePath(status: ReportStatus, before?: number) {
  const params = new URLSearchParams({ status })
  if (before !== undefined) params.set("before", String(before))
  return `${ADMIN_REPORTS_PAGE}?${params.toString()}`
}

function ReportCard({
  report,
  dateFormat,
  fetcher,
  now,
  onDelete,
}: {
  readonly report: StoredCardReport
  readonly dateFormat: Intl.DateTimeFormat
  readonly fetcher: FetcherWithComponents<Awaited<ReturnType<typeof cardReportReviewAction>>>
  readonly now: number
  readonly onDelete: (id: number) => void
}) {
  const { t, i18n } = useTranslation()
  const language = i18n.resolvedLanguage
  const busy = fetcher.state !== "idle"
  const intent =
    busy && fetcher.formData?.get("id") === String(report.id)
      ? fetcher.formData.get("intent")
      : null
  const cardName = report.cardNo ?? `印刷 #${String(report.printingIntId)}`
  const card =
    report.cardNo === null
      ? printingPath({
          cardNo: "",
          cardNoState: "none",
          ...(report.printingIntId === null ? {} : { intId: report.printingIntId }),
        })
      : printingPath({ cardNo: report.cardNo })
  const daysToClear =
    report.contact !== null && report.processedAt !== null
      ? Math.floor((report.processedAt + REPORT_CONTACT_RETENTION_MS - now) / REPORT_DAY_MS)
      : null
  const clearContact =
    daysToClear === null
      ? null
      : daysToClear < 1
        ? t("adminReports.contactClearsToday")
        : t("adminReports.contactClearsIn", {
            days: new Intl.NumberFormat(language, {
              style: "unit",
              unit: "day",
              unitDisplay: "long",
            }).format(daysToClear),
          })
  const details = [
    ["回報編號", String(report.id)],
    ["版次", report.edition.toUpperCase()],
    ["介面語言", report.uiLanguage],
    ["資料版本", report.dataVersion],
    [t("adminReports.createdAt"), dateFormat.format(report.createdAt), language],
    [
      t("adminReports.processedAt"),
      report.processedAt === null ? "—" : dateFormat.format(report.processedAt),
      language,
    ],
    [
      "聯絡方式（僅維護者可見）",
      <>
        {report.contact ?? "—"}
        {clearContact !== null && (
          <span lang={language} className="block text-12 text-text-2">
            {clearContact}
          </span>
        )}
      </>,
    ],
    ["來源雜湊", report.sourceHash],
  ] as const

  return (
    <article className="min-w-0 space-y-4 rounded-control border border-border bg-surface-1 p-4 md:p-6">
      <header className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2">
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-1">
          <h2 className="text-20 font-semibold wrap-anywhere">
            <Link to={`${card}?ed=${report.edition}`}>{cardName}</Link>
          </h2>
          <span className="text-14 text-text-2">{TYPE[report.type]}</span>
          {report.cardNo !== null && (
            <a
              href={officialCardUrl(report.edition, report.cardNo)}
              target="_blank"
              rel="noreferrer"
              className="text-13 text-accent-text underline"
            >
              官方卡片頁
            </a>
          )}
        </div>
        <span className="rounded-badge bg-surface-3 px-2 py-1 text-13 font-medium text-text-1">
          {STATUS[report.status]}
        </span>
      </header>
      <dl className="grid grid-cols-2 gap-x-4 gap-y-3 rounded-control bg-surface-2 p-3 md:grid-cols-4">
        {details.map(([name, value, lang]) => (
          <div key={name} lang={lang} className="min-w-0">
            <dt className="text-12 text-text-2">{name}</dt>
            <dd className="mt-0.5 text-14 wrap-anywhere">{value}</dd>
          </div>
        ))}
      </dl>
      <div>
        <h3 className="text-14 font-semibold">原始說明</h3>
        <p className="mt-1 text-15 wrap-anywhere whitespace-pre-wrap text-text-2">
          {report.description}
        </p>
      </div>
      {report.issueNumber !== null && (
        <a
          href={issueUrl(report.issueNumber)}
          target="_blank"
          rel="noreferrer"
          className="text-14 text-accent-text underline"
        >
          {`GitHub issue #${String(report.issueNumber)}`}
        </a>
      )}
      {report.publishing === 1 && (
        <p className="text-14 text-danger">正在公開或等待確認 GitHub 結果，請勿重複建立 issue。</p>
      )}
      {report.status === "discarded" && (
        <Button
          variant="danger"
          disabled={busy}
          lang={language}
          onClick={() => {
            onDelete(report.id)
          }}
        >
          {intent === "delete" ? t("adminReports.processing") : t("adminReports.delete")}
        </Button>
      )}
      {report.status === "pending" && report.publishing === 0 && (
        <fetcher.Form method="post" className="space-y-3 border-t border-border pt-4">
          <input type="hidden" name="id" value={report.id} />
          <fieldset disabled={busy} className="min-w-0 space-y-3">
            <label className="block text-14 font-semibold">
              公開標題
              <input
                name="title"
                required
                maxLength={REPORT_TITLE_LIMIT}
                defaultValue={reportIssueTitle(report)}
                className={FIELD}
              />
            </label>
            <label className="block text-14 font-semibold">
              公開說明
              <textarea
                name="description"
                required
                maxLength={REPORT_DESCRIPTION_LIMIT}
                rows={4}
                defaultValue={report.description}
                className={`${FIELD} resize-y`}
              />
            </label>
            <p className="text-13 text-text-2">公開前請移除標題或說明中的個人資料。</p>
            <div className="flex flex-wrap justify-end gap-2">
              <Button
                type="submit"
                name="intent"
                value="discard"
                formNoValidate
                variant="danger"
                lang={language}
              >
                {intent === "discard" ? t("adminReports.processing") : t("adminReports.discard")}
              </Button>
              <Button type="submit" name="intent" value="publish" variant="primary" lang={language}>
                {intent === "publish" ? t("adminReports.processing") : t("adminReports.publish")}
              </Button>
            </div>
          </fieldset>
        </fetcher.Form>
      )}
    </article>
  )
}

export function CardReportReviewPage() {
  const { t, i18n } = useTranslation()
  const { status, page, before, now } = useLoaderData<typeof cardReportReviewLoader>()
  const [deletion, setDeletion] = useState<{ id: number } | { count: number } | null>(null)
  const fetcher = useFetcher<typeof cardReportReviewAction>()
  const response = fetcher.data
  // React Router retains completed fetcher data even when the reviewer changes tabs.
  const [tab, setTab] = useState({ status, clearedResult: response })
  if (tab.status !== status) {
    setTab({
      status,
      clearedResult: response?.status === tab.status ? response : tab.clearedResult,
    })
    setDeletion(null)
  }
  const busy = fetcher.state !== "idle"
  const result =
    !busy && response?.status === status && response !== tab.clearedResult
      ? response.result
      : undefined
  const discardedCount = page?.discardedCount ?? 0
  const bulkDeletion = deletion !== null && "count" in deletion
  const error =
    result && "error" in result
      ? (REVIEW_ERRORS.find((code) => code === result.error) ?? "server-error")
      : null
  const dateFormat = new Intl.DateTimeFormat(i18n.resolvedLanguage, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZoneName: "shortOffset",
  })
  useThemeAttributes()
  function confirmDeletion() {
    if (deletion === null || busy) return
    const form =
      "count" in deletion
        ? { intent: "delete-all", count: String(deletion.count) }
        : { intent: "delete", id: String(deletion.id) }
    void fetcher.submit(form, { method: "post" })
    setDeletion(null)
  }

  return (
    <main lang="zh-Hant" className="mx-auto w-full max-w-240 space-y-5 px-4 py-6 md:px-6 md:py-10">
      <title>卡片回報審核</title>
      <meta name="robots" content="noindex" />
      <h1 className="text-24 font-semibold text-text-1">卡片回報審核</h1>
      {result &&
        (error ? (
          <p role="alert" lang={i18n.resolvedLanguage} className="text-14 text-danger">
            {t(`adminReports.errors.${error}`)}
          </p>
        ) : (
          <p role="status" lang={i18n.resolvedLanguage} className="text-14 text-text-1">
            {"issueNumber" in result ? (
              <a
                href={issueUrl(result.issueNumber)}
                target="_blank"
                rel="noreferrer"
                className="text-accent-text underline"
              >
                {t("adminReports.published", { issueNumber: result.issueNumber })}
              </a>
            ) : "deleted" in result ? (
              result.deleted === 1 ? (
                t("adminReports.deleted")
              ) : (
                t("adminReports.deletedMany", { count: result.deleted })
              )
            ) : (
              t("adminReports.discarded")
            )}
          </p>
        ))}
      <nav aria-label="回報狀態" className="flex flex-wrap gap-2">
        {REPORT_STATUSES.map((item) => (
          // The shared Link sets text-accent-text, which cn does not override on the accent fill.
          <RouterLink
            key={item}
            to={queuePath(item)}
            aria-current={item === status ? "page" : undefined}
            className={cn(
              "rounded-button border px-4 py-2 text-14 font-semibold",
              item === status
                ? "border-accent bg-accent text-accent-ink"
                : "border-border-strong text-accent-text hover:bg-surface-2",
            )}
          >
            {STATUS[item]}
          </RouterLink>
        ))}
      </nav>
      {status === "discarded" && discardedCount > 0 && (
        <Button
          variant="danger"
          disabled={busy}
          lang={i18n.resolvedLanguage}
          onClick={() => {
            setDeletion({ count: discardedCount })
          }}
        >
          {busy && fetcher.formData?.get("intent") === "delete-all"
            ? t("adminReports.processing")
            : t("adminReports.deleteAll")}
        </Button>
      )}
      {page === null ? (
        <p role="alert" className="text-15 text-danger">
          無法載入回報。請確認 Access 登入與站台設定。
        </p>
      ) : page.reports.length === 0 ? (
        <p className="rounded-control border border-border bg-surface-1 p-5 text-text-2">
          {`目前沒有${STATUS[status]}的回報。`}
        </p>
      ) : (
        <div className="space-y-4">
          {page.reports.map((report) => (
            <ReportCard
              key={report.id}
              report={report}
              dateFormat={dateFormat}
              fetcher={fetcher}
              now={now}
              onDelete={(id) => {
                setDeletion({ id })
              }}
            />
          ))}
        </div>
      )}
      <Dialog
        open={deletion !== null}
        onClose={() => {
          setDeletion(null)
        }}
        title={bulkDeletion ? t("adminReports.deleteAll") : t("adminReports.delete")}
        variant="center"
        footer={
          <div lang={i18n.resolvedLanguage} className="flex gap-2">
            <Button variant="danger" onClick={confirmDeletion} disabled={busy}>
              {bulkDeletion ? t("adminReports.deleteAll") : t("adminReports.delete")}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                setDeletion(null)
              }}
            >
              {t("settings.resetCancel")}
            </Button>
          </div>
        }
      >
        <p lang={i18n.resolvedLanguage} className="text-14 text-text-2">
          {deletion !== null &&
            ("count" in deletion
              ? t("adminReports.confirmDeleteAll", { count: deletion.count })
              : t("adminReports.confirmDelete", { id: deletion.id }))}
        </p>
      </Dialog>
      {page !== null && (
        <div className="flex justify-between gap-4 text-14">
          {before !== null && <Link to={queuePath(status)}>最新回報</Link>}
          {page.next !== null && (
            <Link to={queuePath(status, page.next)} className="ml-auto">
              較早回報
            </Link>
          )}
        </div>
      )}
    </main>
  )
}
