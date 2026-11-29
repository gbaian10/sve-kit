import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, expect, it, vi } from "vitest"

import { createDeck } from "../../domain/deck/model"
import { decksStore } from "../../settings"
import { renderInRouter } from "../../test-utils"
import { DeckSyncStatus } from "./DeckSyncStatus"

const draft = createDeck(
  {
    name: "Local edit",
    edition: "jp",
    basis: { kind: "class", classCode: "neutral" },
  },
  new Date(),
)

afterEach(() => {
  vi.restoreAllMocks()
})

it("can save an unsynced edit as a separate deck after a conflict", async () => {
  const save = vi.spyOn(decksStore, "save").mockResolvedValue(undefined)
  const clear = vi.spyOn(decksStore, "clearDraft").mockImplementation(() => undefined)
  await renderInRouter(<DeckSyncStatus sync={{ status: "conflict", drafts: [draft] }} />)
  expect(screen.getByRole("status")).toHaveTextContent("其他裝置已變更這副牌組")
  await userEvent.click(screen.getByRole("button", { name: "另存副本" }))
  await waitFor(() => {
    expect(clear).toHaveBeenCalledWith(draft.id)
  })
  expect(save).toHaveBeenCalledOnce()
  const copied = save.mock.calls[0]?.[0]
  expect(copied).toMatchObject({ name: "Local edit（複製）", basis: draft.basis })
  expect(copied?.id).not.toBe(draft.id)
})

it("keeps the draft available while sign-in must happen in a new tab", async () => {
  await renderInRouter(<DeckSyncStatus sync={{ status: "session-expired", drafts: [draft] }} />)
  const signIn = within(screen.getByRole("status")).getByRole("link", { name: "登入" })
  expect(signIn).toHaveAttribute("href", "/account")
  expect(signIn).toHaveAttribute("target", "_blank")
  expect(screen.getByText("草稿「Local edit」尚未儲存。")).toBeVisible()
  expect(screen.getByRole("button", { name: "另存副本" })).toBeDisabled()
})
