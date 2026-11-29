// @vitest-environment-options {"url":"https://dev.svekit.app"}
import "fake-indexeddb/auto"

import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, expect, it, vi } from "vitest"

import type { Account } from "../../domain/accounts"
import { accountSession } from "../../settings"
import { renderInRouter } from "../../test-utils"
import { AccountPage } from "./AccountPage"

const providerForm = (button: HTMLElement) => button.closest("form")

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it("recovers an unavailable sign-in screen and exposes both provider forms", async () => {
  let pending = true
  vi.stubGlobal("fetch", (path: string) =>
    Promise.resolve(
      pending || path !== "/api/account"
        ? new Response(null, { status: 503 })
        : Response.json({ account: null, providers: ["google", "discord"] }),
    ),
  )
  await renderInRouter(<AccountPage />, { initialEntries: ["/account?result=state"] })
  expect(await screen.findByText("登入連線已失效，請重新開始。")).toBeVisible()
  expect(await screen.findByRole("alert")).toHaveTextContent("帳號操作失敗")
  pending = false
  await userEvent.click(screen.getByRole("button", { name: "重試" }))
  const google = await screen.findByRole("button", { name: "使用 Google 帳戶登入" })
  const discord = screen.getByRole("button", { name: "使用 Discord 登入" })
  expect(providerForm(google)).toHaveAttribute("action", "/api/auth/google/login")
  expect(providerForm(google)).toHaveAttribute("method", "post")
  expect(google.querySelector("svg")).toBeInTheDocument()
  expect(discord.querySelector("svg")).toBeInTheDocument()
  expect(providerForm(discord)).toHaveAttribute("action", "/api/auth/discord/login")
  expect(screen.getByRole("link", { name: "繼續使用本機牌組" })).toHaveAttribute("href", "/decks")
})

it("exports the signed-in account, guards the last sign-in method and confirms account deletion", async () => {
  const google = { provider: "google", name: "Preview Player", email: null } as const
  const discord = { provider: "discord", name: "", email: "player@example.test" } as const
  const account: Account = { id: "test-owner", identities: [google, discord] }
  const exports = vi.fn()
  const revoke = vi.fn()
  vi.stubGlobal(
    "URL",
    class extends URL {
      static override createObjectURL(value: Blob) {
        exports(value)
        return "blob:synthetic-export"
      }

      static override revokeObjectURL(value: string) {
        revoke(value)
      }
    },
  )
  const anchorClick = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
    this: HTMLAnchorElement,
  ) {
    expect(this.download).toBe("sve-kit-account.json")
  })
  const deleteAttempts = vi.fn()
  vi.stubGlobal("fetch", (path: string, init?: RequestInit) => {
    if (path === "/api/account" && init?.method !== "DELETE")
      return Promise.resolve(Response.json({ account, providers: ["google", "discord"] }))
    expect(new Headers(init?.headers).get("X-Sve-Account")).toBe(account.id)
    if (path === "/api/account/decks") return Promise.resolve(Response.json([]))
    if (path === "/api/account/export")
      return Promise.resolve(Response.json({ account, decks: [], shares: [] }))
    if (path === "/api/account/identities/discord" && init?.method === "DELETE") {
      account.identities = [google]
      return Promise.resolve(Response.json(null))
    }
    if (path === "/api/account" && init?.method === "DELETE") deleteAttempts()
    return Promise.resolve(new Response(null, { status: 503 }))
  })
  await accountSession(true)
  await renderInRouter(<AccountPage />, { initialEntries: ["/account?result=signed-in"] })
  const identity = (provider: string) =>
    screen
      .getAllByRole("listitem")
      .find((item) => within(item).queryByText(provider, { exact: true }))
  await screen.findByRole("heading", { name: "登入方式" })
  expect(screen.getByText(discord.email)).toBeVisible()
  await userEvent.click(screen.getByRole("button", { name: "匯出我的資料" }))
  await waitFor(() => {
    expect(anchorClick).toHaveBeenCalledOnce()
  })
  expect(exports).toHaveBeenCalledWith(expect.any(Blob))
  const discordRow = identity("Discord")
  if (!discordRow) throw new Error("Discord identity missing")
  await userEvent.click(within(discordRow).getByRole("button", { name: "解綁" }))
  const link = await screen.findByRole("button", { name: "綁定 Discord" })
  expect(providerForm(link)).toHaveAttribute("action", "/api/auth/discord/link?account=test-owner")
  expect(screen.getByRole("button", { name: "解綁" })).toBeDisabled()

  await userEvent.click(screen.getByRole("button", { name: "刪除帳號" }))
  const dialog = screen.getByRole("dialog", { name: "刪除帳號" })
  expect(deleteAttempts).not.toHaveBeenCalled()
  await userEvent.click(within(dialog).getByRole("button", { name: "永久刪除" }))
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("帳號操作失敗")
  expect(deleteAttempts).toHaveBeenCalledOnce()
})
