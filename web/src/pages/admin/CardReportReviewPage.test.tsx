import { act, render, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { I18nextProvider } from "react-i18next"
import { createMemoryRouter, RouterProvider } from "react-router"
import { afterEach, expect, it, vi } from "vitest"

import {
  ADMIN_REPORTS_API,
  ADMIN_REPORTS_PAGE,
  REPORT_DAY_MS,
  type ReportPage,
  type StoredCardReport,
} from "../../domain/card-report"
import { createI18n, type UiLanguage } from "../../i18n"
import { CardReportReviewPage } from "./CardReportReviewPage"
import { cardReportReviewAction, cardReportReviewLoader } from "./report-route"

const pendingReport: StoredCardReport = {
  id: 1,
  cardNo: "BP01-001",
  printingIntId: null,
  edition: "jp",
  uiLanguage: "ja",
  dataVersion: "test",
  type: "data",
  description: "A report for review.",
  contact: null,
  sourceHash: "test",
  createdAt: Date.parse("2026-12-05T13:46:00Z"),
  status: "pending",
  issueNumber: null,
  processedAt: null,
  publishing: 0,
}

function mockQueue(report: StoredCardReport = pendingReport, initialDiscardedCount?: number) {
  let discardedCount = initialDiscardedCount
  const review = vi.fn<typeof fetch>()
  let reports = [report]
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    if (url.startsWith(`${ADMIN_REPORTS_API}?status=`))
      return Response.json({
        reports: url.endsWith(`=${report.status}`) ? reports : [],
        next: null,
        ...(discardedCount === undefined ? {} : { discardedCount }),
      } satisfies ReportPage)
    const response = await review(url, init)
    if (response.ok) {
      reports = []
      if (discardedCount !== undefined) discardedCount = 0
    }
    return response
  })
  return review
}

async function renderQueue(language: UiLanguage, status = "pending") {
  const i18n = await createI18n(language)
  const router = createMemoryRouter(
    [
      {
        path: ADMIN_REPORTS_PAGE,
        Component: CardReportReviewPage,
        loader: cardReportReviewLoader,
        action: cardReportReviewAction,
        hydrateFallbackElement: <></>,
      },
    ],
    { initialEntries: [`${ADMIN_REPORTS_PAGE}?status=${status}`] },
  )
  render(
    <I18nextProvider i18n={i18n}>
      <RouterProvider router={router} />
    </I18nextProvider>,
  )
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.unstubAllEnvs()
  vi.useRealTimers()
})

it.each([
  [
    "zh-TW",
    "送出時間",
    "處理時間",
    "2026年12月5日 下午9:46 [GMT+8]",
    "2026年12月6日 上午12:05 [GMT+8]",
  ],
  ["ja", "送信日時", "処理日時", "2026年12月5日 21:46 GMT+8", "2026年12月6日 0:05 GMT+8"],
  [
    "en",
    "Submitted at",
    "Processed at",
    "Dec 5, 2026, 9:46 PM GMT+8",
    "Dec 6, 2026, 12:05 AM GMT+8",
  ],
] as const)(
  "shows local submission and processing times in %s",
  async (language, submittedLabel, processedLabel, submittedTime, processedTime) => {
    vi.stubEnv("TZ", "Asia/Taipei")
    mockQueue({
      ...pendingReport,
      status: "published",
      issueNumber: 987,
      processedAt: Date.parse("2026-12-05T16:05:00Z"),
    })
    await renderQueue(language, "published")

    expect((await screen.findByText(submittedLabel)).nextElementSibling).toHaveTextContent(
      submittedTime,
    )
    expect(screen.getByText(processedLabel).nextElementSibling).toHaveTextContent(processedTime)
    expect(screen.queryByRole("button")).not.toBeInTheDocument()
  },
)

it("keeps a rejected publication available to retry and links the issue after success", async () => {
  const user = userEvent.setup()
  const publication = Promise.withResolvers<Response>()
  const review = mockQueue()
    .mockReturnValueOnce(publication.promise)
    .mockResolvedValueOnce(Response.json({ issueNumber: 987 }))
  await renderQueue("zh-TW")

  await user.click(await screen.findByRole("button", { name: "公開成 issue" }))
  expect(await screen.findByRole("button", { name: "處理中…" })).toBeDisabled()
  expect(screen.getByRole("button", { name: "丟掉" })).toBeDisabled()
  publication.resolve(Response.json({ error: "issue-rejected" }, { status: 502 }))
  expect(await screen.findByRole("alert")).toHaveTextContent("GitHub 拒絕建立 issue")

  const report = screen.getByRole("article")
  const retry = within(report).getByRole("button", { name: "公開成 issue" })
  expect(retry).toBeEnabled()
  await user.click(retry)

  const banner = await screen.findByRole("status")
  const link = within(banner).getByRole("link", { name: "已公開成 issue #987" })
  expect(link).toHaveAttribute("href", "https://github.com/gbaian10/sve-kit/issues/987")
  expect(link).toHaveAttribute("target", "_blank")
  expect(screen.queryByRole("article")).not.toBeInTheDocument()
  expect(review.mock.calls.map(([url]) => url)).toEqual([
    "/api/admin/reports/1/publish",
    "/api/admin/reports/1/publish",
  ])
})

it("keeps an in-flight publication disabled across status tabs and retains navigation focus", async () => {
  const user = userEvent.setup()
  const publication = Promise.withResolvers<Response>()
  mockQueue().mockReturnValueOnce(publication.promise)
  await renderQueue("zh-TW")

  await user.click(await screen.findByRole("button", { name: "公開成 issue" }))
  expect(await screen.findByRole("button", { name: "處理中…" })).toBeDisabled()

  const publishedTab = screen.getByRole("link", { name: "已公開" })
  const pendingTab = screen.getByRole("link", { name: "待審" })
  publishedTab.focus()
  await user.keyboard("{Enter}")
  await screen.findByText("目前沒有已公開的回報。")
  await user.click(screen.getByRole("link", { name: "待審" }))
  const report = await screen.findByRole("article")

  const publishButton = within(report).getByRole("button", { name: /^(公開成 issue|處理中…)$/u })
  expect(publishButton).toBeDisabled()
  expect(publishButton).toHaveTextContent("處理中…")
  expect(pendingTab).toHaveFocus()

  publication.resolve(Response.json({ issueNumber: 987 }))
  expect(await screen.findByRole("link", { name: "已公開成 issue #987" })).toBeInTheDocument()
})

it("shows a background publication failure when returning to the pending tab", async () => {
  const user = userEvent.setup()
  const publication = Promise.withResolvers<Response>()
  mockQueue().mockReturnValueOnce(publication.promise)
  await renderQueue("zh-TW")

  await user.click(await screen.findByRole("button", { name: "公開成 issue" }))
  await user.click(screen.getByRole("link", { name: "已公開" }))
  await screen.findByText("目前沒有已公開的回報。")
  await act(async () => {
    publication.resolve(Response.json({ error: "issue-rejected" }, { status: 502 }))
    await publication.promise
  })
  expect(screen.queryByRole("alert")).not.toBeInTheDocument()

  await user.click(screen.getByRole("link", { name: "待審" }))
  expect(await screen.findByRole("alert")).toHaveTextContent("GitHub 拒絕建立 issue")
  expect(screen.getByRole("button", { name: "公開成 issue" })).toBeEnabled()
})

it.each([
  ["published", 58, "Clears in 2 days"],
  ["discarded", 59.5, "Clears today"],
  ["pending", null, null],
] as const)(
  "shows the contact countdown for a %s report with contact",
  async (status, age, text) => {
    vi.setSystemTime(new Date("2026-12-05T13:46:00Z"))
    mockQueue({
      ...pendingReport,
      status,
      contact: "card@example.test",
      issueNumber: status === "published" ? 987 : null,
      processedAt: age === null ? null : Date.now() - age * REPORT_DAY_MS,
    })
    await renderQueue("en", status)
    await screen.findByText(/^card@example\.test/u)
    if (text === null) expect(screen.queryByText(/^Clears/u)).not.toBeInTheDocument()
    else expect(screen.getByText(text)).toBeInTheDocument()
  },
)

const discardedReport: StoredCardReport = {
  ...pendingReport,
  status: "discarded",
  processedAt: pendingReport.createdAt,
}

it("requires confirmation before deleting one discarded report", async () => {
  const user = userEvent.setup()
  const review = mockQueue(discardedReport, 1).mockResolvedValueOnce(Response.json({ deleted: 1 }))
  await renderQueue("en", "discarded")

  const deleteButton = within(await screen.findByRole("article")).getByRole("button", {
    name: "Delete",
  })
  await user.click(deleteButton)
  const dialog = await screen.findByRole("dialog")
  expect(dialog).toHaveTextContent("Permanently delete report #1?")
  await user.click(within(dialog).getByRole("button", { name: "Cancel" }))
  expect(review).not.toHaveBeenCalled()
  expect(deleteButton).toBeEnabled()

  await user.click(deleteButton)
  await user.click(
    within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete" }),
  )
  expect(await screen.findByRole("status")).toHaveTextContent("Permanently deleted 1 report.")
  expect(screen.queryByRole("article")).not.toBeInTheDocument()
  expect(review).toHaveBeenCalledExactlyOnceWith("/api/admin/reports/1", expect.anything())

  await user.click(screen.getByRole("link", { name: "待審" }))
  expect(await screen.findByText("目前沒有待審的回報。")).toBeInTheDocument()
  expect(screen.queryByRole("status")).not.toBeInTheDocument()
  await user.click(screen.getByRole("link", { name: "已丟掉" }))
  expect(await screen.findByText("目前沒有已丟掉的回報。")).toBeInTheDocument()
  expect(screen.queryByRole("status")).not.toBeInTheDocument()
})

it("confirms the total discarded count and shows a failed bulk deletion", async () => {
  const user = userEvent.setup()
  const review = mockQueue(discardedReport, 31)
    .mockResolvedValueOnce(Response.json({ error: "discarded-count-changed" }, { status: 409 }))
    .mockResolvedValueOnce(Response.json({ deleted: 31 }))
  await renderQueue("en", "discarded")

  async function confirmBulkDeletion() {
    await user.click(await screen.findByRole("button", { name: "Delete all" }))
    const dialog = await screen.findByRole("dialog")
    expect(dialog).toHaveTextContent("31 total")
    await user.click(within(dialog).getByRole("button", { name: "Delete all" }))
  }
  await confirmBulkDeletion()
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "The number of discarded reports changed.",
  )
  expect(screen.getByRole("article")).toBeInTheDocument()
  await confirmBulkDeletion()
  expect(await screen.findByRole("status")).toHaveTextContent("Permanently deleted 31 reports.")
  expect(screen.queryByRole("article")).not.toBeInTheDocument()
  expect(review).toHaveBeenLastCalledWith(
    "/api/admin/reports/delete-discarded",
    expect.objectContaining({ method: "POST", body: JSON.stringify({ count: 31 }) }),
  )
})

it("reports a failed discard and confirms a successful retry", async () => {
  const user = userEvent.setup()
  const review = mockQueue()
    .mockRejectedValueOnce(new TypeError("Network request failed"))
    .mockResolvedValueOnce(Response.json({ status: "discarded" }))
  await renderQueue("en")

  await user.click(await screen.findByRole("button", { name: "Discard" }))
  expect(await screen.findByRole("alert")).toHaveTextContent("Couldn’t process the report")

  await user.click(within(screen.getByRole("article")).getByRole("button", { name: "Discard" }))
  expect(await screen.findByRole("status")).toHaveTextContent("Report discarded.")
  expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  expect(screen.queryByRole("article")).not.toBeInTheDocument()
  expect(review.mock.calls.map(([url]) => url)).toEqual([
    "/api/admin/reports/1/discard",
    "/api/admin/reports/1/discard",
  ])
})
