import type { UiLanguage } from "../i18n/languages"

export const CARD_REPORT_PATH = "/api/card-reports"
export const CARD_REPORT_TYPES = ["data", "mapping", "translation", "rules", "other"] as const
export const REPORT_DESCRIPTION_LIMIT = 2000
export const REPORT_CONTACT_LIMIT = 200
export const REPORT_DAILY_LIMIT_ERROR = "daily-limit-reached"
export const REPORT_TURNSTILE_ACTION = "card_report"
export const TEST_TURNSTILE_SITE_KEY = "1x00000000000000000000AA"

export const CARD_REPORT_REPOSITORY = "gbaian10/sve-kit"

export type ReportType = (typeof CARD_REPORT_TYPES)[number]

export interface CardReportMetadata {
  readonly cardNo: string | null
  readonly printingIntId: number | null
  readonly edition: "jp" | "en"
  readonly uiLanguage: UiLanguage
  readonly dataVersion: string
}

export interface CardReportInput extends CardReportMetadata {
  readonly type: ReportType
  readonly description: string
  readonly contact: string
  readonly token: string
}

export const ADMIN_REPORTS_PAGE = "/admin/reports"
export const ADMIN_REPORTS_API = "/api/admin/reports"
export const REPORT_STATUSES = ["pending", "published", "discarded"] as const
export const REPORT_TITLE_LIMIT = 256
export const REPORT_DAY_MS = 86_400_000
export const REPORT_CONTACT_RETENTION_MS = 60 * REPORT_DAY_MS

export type ReportStatus = (typeof REPORT_STATUSES)[number]

export interface StoredCardReport extends CardReportMetadata {
  readonly id: number
  readonly type: ReportType
  readonly description: string
  readonly contact: string | null
  readonly sourceHash: string
  readonly createdAt: number
  readonly status: ReportStatus
  readonly issueNumber: number | null
  readonly processedAt: number | null
  readonly publishing: 0 | 1
}

export interface ReportPage {
  readonly reports: readonly StoredCardReport[]
  readonly next: number | null
  readonly discardedCount?: number
}

export function reportIssueTitle(report: CardReportMetadata & { readonly type: ReportType }) {
  const card = report.cardNo ?? `Printing ${String(report.printingIntId)}`
  return `[${report.edition.toUpperCase()}] ${card} · ${report.type}`
}
