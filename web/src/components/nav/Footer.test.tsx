import { screen } from "@testing-library/react"
import { expect, it } from "vitest"

import { renderInRouter } from "../../test-utils"
import { Footer } from "./Footer"

it("links the card data date to the settings page's about section", async () => {
  await renderInRouter(<Footer dataVersion="preview-20261129T101433Z-0001" />)
  expect(screen.getByRole("link", { name: "卡表資料：2026-11-29" })).toHaveAttribute(
    "href",
    "/settings#settings-about",
  )
})

it("shows the card data without a link until the snapshot loads", async () => {
  await renderInRouter(<Footer />)
  expect(screen.queryByRole("link")).not.toBeInTheDocument()
  expect(screen.getByText(/^卡表資料：/)).toBeInTheDocument()
})
