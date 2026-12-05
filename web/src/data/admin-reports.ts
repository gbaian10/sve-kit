import { ADMIN_REPORTS_API, type ReportPage } from "../domain/card-report"

type ReviewResult =
  { error: string } | { issueNumber: number } | { status: "discarded" } | { deleted: number }

type ReviewOperation =
  | {
      intent: "publish"
      id: string
      draft: { title: FormDataEntryValue | null; description: FormDataEntryValue | null }
    }
  | { intent: "discard" | "delete"; id: string }
  | { intent: "delete-all"; count: number }

export async function loadReportPage(params: URLSearchParams, signal: AbortSignal) {
  const response = await fetch(`${ADMIN_REPORTS_API}?${params.toString()}`, {
    cache: "no-store",
    redirect: "error",
    signal,
  })
  return response.ok ? ((await response.json()) as ReportPage) : null
}

export async function reviewCardReport(
  operation: ReviewOperation,
  signal: AbortSignal,
): Promise<ReviewResult> {
  const { intent } = operation
  const path =
    intent === "delete-all"
      ? "delete-discarded"
      : intent === "delete"
        ? operation.id
        : `${operation.id}/${intent}`
  const payload =
    intent === "publish"
      ? operation.draft
      : intent === "delete-all"
        ? { count: operation.count }
        : {}
  const response = await fetch(`${ADMIN_REPORTS_API}/${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    cache: "no-store",
    redirect: "error",
    signal,
  })
  const body = (await response.json().catch(() => null)) as {
    error?: unknown
    issueNumber?: unknown
    status?: unknown
    deleted?: unknown
  } | null
  if (!response.ok) return { error: typeof body?.error === "string" ? body.error : "server-error" }
  if (intent === "discard" && body?.status === "discarded") return { status: "discarded" }
  const deleted = body?.deleted
  if (typeof deleted === "number" && Number.isSafeInteger(deleted)) {
    if (
      (intent === "delete" && deleted === 1) ||
      (intent === "delete-all" && deleted === operation.count)
    )
      return { deleted }
  }
  const issueNumber = body?.issueNumber
  if (
    intent === "publish" &&
    typeof issueNumber === "number" &&
    Number.isSafeInteger(issueNumber) &&
    issueNumber > 0
  )
    return { issueNumber }
  return { error: "server-error" }
}
