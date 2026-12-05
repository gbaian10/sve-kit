import { render, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { I18nextProvider } from "react-i18next"
import { createMemoryRouter, RouterProvider } from "react-router"
import { afterEach, expect, it, vi } from "vitest"

import {
  ADMIN_REPORTS_API,
  ADMIN_REPORTS_PAGE,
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

function mockQueue(report: StoredCardReport = pendingReport) {
  const review = vi.fn<typeof fetch>()
  let reports = [report]
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    if (url === `${ADMIN_REPORTS_API}?status=${report.status}`)
      return Response.json({ reports, next: null } satisfies ReportPage)
    const response = await review(url, init)
    if (response.ok) reports = []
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
