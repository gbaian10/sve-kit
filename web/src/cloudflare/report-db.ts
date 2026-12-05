import type {
  CardReportInput,
  ReportPage,
  ReportStatus,
  StoredCardReport,
} from "../domain/card-report"
import type { D1Database } from "./db"

const DAY_MS = 86_400_000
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
  const day = Math.floor(now / DAY_MS) * DAY_MS
  const [inserted] = await db.batch<{ id: number }>([
    db
      .prepare(
        `
      INSERT INTO card_reports (
        card_no, printing_int_id, edition, ui_language, data_version, type, description,
        contact, source_hash, created_at
      )
      SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, ?
      WHERE (SELECT count(*) FROM card_reports WHERE created_at >= ? AND created_at < ?) < ?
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
        day + DAY_MS,
        DAILY_LIMIT,
      ),
    db
      .prepare(
        `
      UPDATE card_reports SET contact = NULL
      WHERE contact IS NOT NULL AND processed_at IS NOT NULL AND processed_at <= ?
    `,
      )
      .bind(now - 60 * DAY_MS),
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
  return { reports, next: results.length > PAGE_SIZE ? (reports.at(-1)?.id ?? null) : null }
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
