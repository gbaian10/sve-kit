import {
  type CardReportInput,
  REPORT_CONTACT_RETENTION_MS,
  REPORT_DAY_MS,
  type ReportPage,
  type ReportStatus,
  type StoredCardReport,
} from "../domain/card-report"
import type { D1Database } from "./db"

const DAILY_LIMIT = 100
const PAGE_SIZE = 30
const REPORT = `
  id, card_no AS cardNo, printing_int_id AS printingIntId, edition, ui_language AS uiLanguage,
  data_version AS dataVersion, type, description, contact, source_hash AS sourceHash,
  created_at AS createdAt, status, issue_number AS issueNumber, processed_at AS processedAt, publishing
`

export async function insertCardReport(
  db: D1Database,
  report: CardReportInput,
  sourceHash: string,
  now: number,
): Promise<boolean> {
  const day = Math.floor(now / REPORT_DAY_MS) * REPORT_DAY_MS
  // Report IDs are part of issue references, so deleted IDs must never be reused.
  const [inserted] = await db.batch<{ id: number }>([
    db
      .prepare(
        `
      INSERT INTO card_reports (
        id, card_no, printing_int_id, edition, ui_language, data_version, type, description,
        contact, source_hash, created_at
      )
      SELECT 1 + max(
        coalesce((SELECT max(id) FROM card_reports), 0),
        coalesce((SELECT max(highest_deleted_id) FROM card_report_deletions_by_day), 0)
      ), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?
      WHERE (SELECT count(*) FROM card_reports WHERE created_at >= ? AND created_at < ?)
        + coalesce((SELECT deleted_count FROM card_report_deletions_by_day WHERE utc_day = ?), 0) < ?
      RETURNING id
    `,
      )
      .bind(
        report.cardNo,
        report.printingIntId,
        report.edition,
        report.uiLanguage,
        report.dataVersion,
        report.type,
        report.description,
        report.contact || null,
        sourceHash,
        now,
        day,
        day + REPORT_DAY_MS,
        day,
        DAILY_LIMIT,
      ),
    db
      .prepare(
        `
      UPDATE card_reports SET contact = NULL
      WHERE contact IS NOT NULL AND processed_at IS NOT NULL AND processed_at <= ?
    `,
      )
      .bind(now - REPORT_CONTACT_RETENTION_MS),
  ])
  return (inserted?.results.length ?? 0) === 1
}

export async function listCardReports(
  db: D1Database,
  status: ReportStatus,
  before: number | null,
): Promise<ReportPage> {
  const { results } = await db
    .prepare(
      `
    SELECT ${REPORT} FROM card_reports
    WHERE status = ? ${before === null ? "" : "AND id < ?"}
    ORDER BY id DESC LIMIT ?
  `,
    )
    .bind(status, ...(before === null ? [] : [before]), PAGE_SIZE + 1)
    .all<StoredCardReport>()
  const reports = results.slice(0, PAGE_SIZE)
  const next = results.length > PAGE_SIZE ? (reports.at(-1)?.id ?? null) : null
  if (status !== "discarded") return { reports, next }
  const count = await db
    .prepare("SELECT count(*) AS count FROM card_reports WHERE status = 'discarded'")
    .first<{ count: number }>()
  return { reports, next, discardedCount: count?.count ?? 0 }
}

export function deleteDiscardedReport(db: D1Database, id: number) {
  return db
    .prepare("DELETE FROM card_reports WHERE id = ? AND status = 'discarded' RETURNING id")
    .bind(id)
    .first<{ id: number }>()
}

export async function deleteAllDiscardedReports(db: D1Database, expectedCount: number) {
  const [, deleted] = await db.batch<{ count: number }>([
    db
      .prepare(
        `
      WITH snapshot AS MATERIALIZED (
        SELECT count(*) AS count FROM card_reports WHERE status = 'discarded'
      )
      DELETE FROM card_reports
      WHERE status = 'discarded' AND (SELECT count FROM snapshot) = ?
    `,
      )
      .bind(expectedCount),
    db.prepare("SELECT changes() AS count"),
  ])
  return deleted?.results[0]?.count ?? 0
}

export function getCardReport(db: D1Database, id: number): Promise<StoredCardReport | null> {
  return db
    .prepare(`SELECT ${REPORT} FROM card_reports WHERE id = ?`)
    .bind(id)
    .first<StoredCardReport>()
}

export function claimCardReport(db: D1Database, id: number) {
  return db
    .prepare(
      `
    UPDATE card_reports SET publishing = 1
    WHERE id = ? AND status = 'pending' AND publishing = 0 RETURNING id
  `,
    )
    .bind(id)
    .first<{ id: number }>()
}

export async function releaseCardReport(db: D1Database, id: number): Promise<void> {
  await db.prepare("UPDATE card_reports SET publishing = 0 WHERE id = ?").bind(id).run()
}

export function finishCardReport(
  db: D1Database,
  id: number,
  status: "published" | "discarded",
  issueNumber: number | null,
) {
  return db
    .prepare(
      `
    UPDATE card_reports SET status = ?, issue_number = ?, processed_at = ?, publishing = 0
    WHERE id = ? AND status = 'pending' AND publishing = ? RETURNING id
  `,
    )
    .bind(status, issueNumber, Date.now(), id, status === "published" ? 1 : 0)
    .first<{ id: number }>()
}
