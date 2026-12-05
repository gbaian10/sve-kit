import {
  ADMIN_REPORTS_API,
  REPORT_DESCRIPTION_LIMIT,
  REPORT_STATUSES,
  REPORT_TITLE_LIMIT,
} from "../domain/card-report"
import { verifyAccess } from "./access"
import { readJsonBody } from "./body"
import { DISALLOWED_REPORT_TEXT } from "./card-report"
import { type D1Database, d1Database } from "./db"
import {
  claimCardReport,
  deleteAllDiscardedReports,
  deleteDiscardedReport,
  finishCardReport,
  getCardReport,
  listCardReports,
  releaseCardReport,
} from "./report-db"
import {
  createIssue,
  IssueRejected,
  type ReportGitHubEnv,
  reportInstallationToken,
} from "./report-github"
import { field } from "./report-http"

export interface AdminReportEnv extends ReportGitHubEnv {
  readonly ACCESS_TEAM_DOMAIN?: string
  readonly ADMIN_ACCESS_AUD?: string
  readonly ADMIN_EMAILS?: string
}

export const adminHeaders = {
  "Cache-Control": "no-store",
  "X-Robots-Tag": "noindex",
}

export function isAdminPath(pathname: string): boolean {
  const admin = /^\/(?:api\/)?admin(?:\/|$)/iu
  if (admin.test(pathname)) return true
  try {
    return admin.test(decodeURIComponent(pathname))
  } catch {
    return false
  }
}

export async function allowsAdmin(request: Request, env: AdminReportEnv): Promise<boolean> {
  const emails = env.ADMIN_EMAILS?.split(",")
    .map((email) => email.trim().toLowerCase())
    .filter(Boolean)
  const audience = env.ADMIN_ACCESS_AUD?.trim()
  if (!emails?.length || !audience) return false
  const claims = await verifyAccess(request, env.ACCESS_TEAM_DOMAIN, audience)
  return claims?.email !== undefined && emails.includes(claims.email.toLowerCase())
}

function json(body: object, status = 200, allow?: string): Response {
  return Response.json(body, {
    status,
    headers: { ...adminHeaders, ...(allow === undefined ? {} : { Allow: allow }) },
  })
}

function error(status: number, code: string): Response {
  return json({ error: code }, status)
}

function positiveInt(text: string): number | null {
  const result = Number(text)
  return /^[1-9][0-9]*$/u.test(text) && Number.isSafeInteger(result) ? result : null
}

async function readIssueDraft(request: Request) {
  try {
    const payload = await readJsonBody(request.body, 32 * 1024)
    const title = field(payload, "title")
    const description = field(payload, "description")
    if (
      typeof title !== "string" ||
      !title.trim() ||
      title.length > REPORT_TITLE_LIMIT ||
      /[\r\n\t]/u.test(title) ||
      DISALLOWED_REPORT_TEXT.test(title) ||
      typeof description !== "string" ||
      !description.trim() ||
      description.length > REPORT_DESCRIPTION_LIMIT ||
      DISALLOWED_REPORT_TEXT.test(description)
    )
      return null
    return { title: title.trim(), description: description.trim() }
  } catch {
    return null
  }
}

async function publish(
  request: Request,
  db: D1Database,
  id: number,
  env: ReportGitHubEnv,
  hostname: string,
) {
  const draft = await readIssueDraft(request)
  if (!draft) return error(400, "invalid-draft")
  const report = await getCardReport(db, id)
  if (!report) return error(404, "not-found")
  if (report.status === "published") return json({ issueNumber: report.issueNumber })
  if (report.status !== "pending" || report.publishing) return error(409, "already-processing")

  const token = await reportInstallationToken(env)
  if (token === null) return error(503, "not-configured")
  if (!(await claimCardReport(db, id))) return error(409, "already-processing")

  try {
    const issueNumber = await createIssue(
      { ...report, description: draft.description },
      draft.title,
      `${hostname}/${String(id)}`,
      token,
    )
    if (!(await finishCardReport(db, id, "published", issueNumber)))
      throw new Error("Could not finalize report")
    return json({ issueNumber })
  } catch (cause) {
    if (cause instanceof IssueRejected) {
      await releaseCardReport(db, id)
      return error(502, "issue-rejected")
    }
    // Keep the claim until the maintainer reconciles the GitHub result.
    console.error("card-report: publication-unconfirmed")
    return error(502, "publication-unconfirmed")
  }
}

export async function serveAdminReports(
  request: Request,
  url: URL,
  binding: unknown,
  env: ReportGitHubEnv,
): Promise<Response> {
  const list = url.pathname === ADMIN_REPORTS_API
  const deleteAll = url.pathname === `${ADMIN_REPORTS_API}/delete-discarded`
  const mutation = /^\/api\/admin\/reports\/([1-9][0-9]*)(?:\/(publish|discard))?$/u.exec(
    url.pathname,
  )
  const id = positiveInt(mutation?.[1] ?? "")
  if (!list && !deleteAll && id === null) return error(404, "not-found")
  const method = list ? "GET" : "POST"
  if (request.method !== method) return json({ error: "method-not-allowed" }, 405, method)
  if (
    !list &&
    (request.headers.get("Origin") !== url.origin ||
      request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase() !==
        "application/json")
  )
    return error(403, "invalid-request")

  const db = d1Database(binding)
  if (!db) return error(503, "not-configured")
  try {
    if (deleteAll) {
      const payload = await readJsonBody(request.body, 1024).catch(() => null)
      const count = field(payload, "count")
      if (typeof count !== "number" || !Number.isSafeInteger(count) || count < 1)
        return error(400, "invalid-request")
      const deleted = await deleteAllDiscardedReports(db, count)
      return deleted === count ? json({ deleted }) : error(409, "discarded-count-changed")
    }
    if (id !== null) {
      if (mutation?.[2] === undefined)
        return (await deleteDiscardedReport(db, id))
          ? json({ deleted: 1 })
          : error(404, "discarded-not-found")
      if (mutation[2] === "publish") return await publish(request, db, id, env, url.hostname)
      const discarded = await finishCardReport(db, id, "discarded", null)
      if (discarded) return json({ status: "discarded" })
      const report = await getCardReport(db, id)
      if (report?.status === "discarded") return json({ status: "discarded" })
      return report ? error(409, "already-processing") : error(404, "not-found")
    }

    const selected = url.searchParams.get("status") ?? "pending"
    const status = REPORT_STATUSES.find((candidate) => candidate === selected)
    const cursor = url.searchParams.get("before")
    const before = cursor === null ? null : positiveInt(cursor)
    if (!status || (cursor !== null && before === null)) return error(400, "invalid-filter")
    return json(await listCardReports(db, status, before))
  } catch {
    console.error("card-report: review")
    return error(502, "server-error")
  }
}
