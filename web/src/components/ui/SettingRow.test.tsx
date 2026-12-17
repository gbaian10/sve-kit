import { render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"

import { SettingRow } from "./SettingRow"

describe("SettingRow", () => {
  it("renders the label, the hint and the control", () => {
    render(
      <SettingRow label="Data saver" hint="Images load on tap">
        <button type="button">control</button>
      </SettingRow>,
    )
    expect(screen.getByText("Data saver")).toBeInTheDocument()
    expect(screen.getByText("Images load on tap")).toBeInTheDocument()
    expect(screen.getByRole("button", { name: "control" })).toBeInTheDocument()
  })
})
