import { screen } from "@testing-library/react"
import { expect, it, vi } from "vitest"

import { DEFAULT_QUERY } from "../../domain/query/model"
import { renderInRouter } from "../../test-utils"
import { SortControls } from "./SortControls"

it("explains the disabled direction when no secondary sort is selected", async () => {
  await renderInRouter(
    <SortControls query={{ ...DEFAULT_QUERY, secondarySort: null }} onChange={vi.fn()} />,
  )

  const direction = screen.getByRole("button", { name: "再依" })
  expect(direction).toBeDisabled()
  expect(direction).toHaveTextContent("無")
})

it.each([
  ["zh-TW", "排序", "新→舊"],
  ["ja", "並び順", "新→旧"],
  ["en", "Sort", "New→old"],
] as const)("names the direction button in %s", async (language, label, newest) => {
  await renderInRouter(<SortControls query={DEFAULT_QUERY} onChange={vi.fn()} />, { language })
  const direction = screen.getByRole("button", { name: `${label}：${newest}` })
  expect(direction).toHaveTextContent(`${newest} ↓`)
  expect(direction).toHaveAttribute("title", newest)
  expect(screen.getByRole("combobox", { name: label })).toHaveValue("set")
})
