import type { ActionFunctionArgs, LoaderFunctionArgs } from "react-router"

import { loadReportPage, reviewCardReport } from "../../data"
import { REPORT_STATUSES } from "../../domain/card-report"

export async function cardReportReviewLoader({ request }: LoaderFunctionArgs) {
  const params = new URL(request.url).searchParams
  const status = REPORT_STATUSES.find((item) => item === params.get("status")) ?? "pending"
  const before = params.get("before")
  const filters = new URLSearchParams({ status })
  if (before) filters.set("before", before)
  const page = await loadReportPage(filters, request.signal).catch(() => null)
  return { status, page, before }
}

export async function cardReportReviewAction({ request }: ActionFunctionArgs) {
  const form = await request.formData()
  const id = form.get("id")
  const intent = form.get("intent")
  if (typeof id !== "string" || (intent !== "publish" && intent !== "discard"))
    return { error: "invalid-draft" }
  return {
    error: await reviewCardReport(
      id,
      intent,
      { title: form.get("title"), description: form.get("description") },
      request.signal,
    ).catch(() => "server-error"),
  }
}
