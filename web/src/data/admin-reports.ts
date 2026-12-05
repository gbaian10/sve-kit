import { ADMIN_REPORTS_API, type ReportPage } from "../domain/card-report"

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
): Promise<string | null> {
  const response = await fetch(`${ADMIN_REPORTS_API}/${id}/${intent}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(intent === "publish" ? draft : {}),
    cache: "no-store",
    redirect: "error",
    signal,
  })
  if (response.ok) return null
  const body = (await response.json().catch(() => null)) as { error?: unknown } | null
  return typeof body?.error === "string" ? body.error : "server-error"
}
