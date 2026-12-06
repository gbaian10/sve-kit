import { describe, expect, it } from "vitest"

import { nearestDelta } from "./follow-cell"

describe("nearestDelta", () => {
  const band = { top: 150, bottom: 900 }

  it("leaves a cell that already fits where it is", () => {
    expect(nearestDelta({ top: 150, bottom: 900 }, band)).toBe(0)
  })

  it("brings a cell below up to the bottom edge and one above down to the top edge", () => {
    expect(nearestDelta({ top: 800, bottom: 1100 }, band)).toBe(200)
    expect(nearestDelta({ top: 50, bottom: 350 }, band)).toBe(-100)
  })

  it("shows the top of a cell taller than the band", () => {
    expect(nearestDelta({ top: 400, bottom: 1400 }, band)).toBe(250)
  })
})
