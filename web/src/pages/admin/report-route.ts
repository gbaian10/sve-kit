import type { ActionFunctionArgs, LoaderFunctionArgs } from "react-router"

import { loadReportPage, reviewCardReport } from "../../data"
import { REPORT_STATUSES } from "../../domain/card-report"

function queueStatus(params: URLSearchParams) {
  return REPORT_STATUSES.find((item) => item === params.get("status")) ?? "pending"
}

export async function cardReportReviewLoader({ request }: LoaderFunctionArgs) {
  const params = new URL(request.url).searchParams
  const status = queueStatus(params)
  const before = params.get("before")
  const filters = new URLSearchParams({ status })
  if (before) filters.set("before", before)
  const page = await loadReportPage(filters, request.signal).catch(() => null)
  return { status, page, before, now: Date.now() }
}

export async function cardReportReviewAction({ request }: ActionFunctionArgs) {
  const status = queueStatus(new URL(request.url).searchParams)
  const result = await submitReview(request)
  return { status, result }
}

async function submitReview(request: Request) {
  const form = await request.formData()
  const id = form.get("id")
  const intent = form.get("intent")
  try {
    if (intent === "delete-all")
      return await reviewCardReport({ intent, count: Number(form.get("count")) }, request.signal)
    if (typeof id !== "string" || !/^[1-9][0-9]*$/u.test(id)) return { error: "invalid-draft" }
    if (intent === "publish")
      return await reviewCardReport(
        { id, intent, draft: { title: form.get("title"), description: form.get("description") } },
        request.signal,
      )
    if (intent === "discard" || intent === "delete")
      return await reviewCardReport({ id, intent }, request.signal)
    return { error: "invalid-draft" }
  } catch {
    return { error: "server-error" }
  }
}
