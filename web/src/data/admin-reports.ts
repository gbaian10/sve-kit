import { ADMIN_REPORTS_API, type ReportPage } from "../domain/card-report"

type ReviewResult = { error: string } | { issueNumber: number } | { status: "discarded" }

export async function loadReportPage(params: URLSearchParams, signal: AbortSignal) {
  const response = await fetch(`${ADMIN_REPORTS_API}?${params.toString()}`, {
    cache: "no-store",
    redirect: "error",
    signal,
  })
  return response.ok ? ((await response.json()) as ReportPage) : null
}

export async function reviewCardReport(
  id: string,
  intent: "discard" | "publish",
  draft: { title: FormDataEntryValue | null; description: FormDataEntryValue | null },
  signal: AbortSignal,
): Promise<ReviewResult> {
  const response = await fetch(`${ADMIN_REPORTS_API}/${id}/${intent}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(intent === "publish" ? draft : {}),
    cache: "no-store",
    redirect: "error",
    signal,
  })
  const body = (await response.json().catch(() => null)) as {
    error?: unknown
    issueNumber?: unknown
    status?: unknown
  } | null
  if (!response.ok) return { error: typeof body?.error === "string" ? body.error : "server-error" }
  if (intent === "discard" && body?.status === "discarded") return { status: "discarded" }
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
