// @vitest-environment node
import { describe, expect, it } from "vitest"

import { objectValue } from "./format-v3/json"
import { isCompatible, readManifest } from "./format-v3/reader"
import { leaderPortraitFrame } from "./leader-portrait"
import { v3Fixture } from "./v3-fixture"

const previous = objectValue(v3Fixture("manifest.json"))
const sample = objectValue(v3Fixture("leader-portraits-4.3.json"))
const current = { ...previous, ...sample }

describe("leader portrait profile", () => {
  it("requires the negotiated field and capability on 4.3 only", () => {
    expect(readManifest(current).manifest).toEqual(current)
    expect(
      isCompatible({ ...current, required_capabilities: previous["required_capabilities"] ?? [] }),
    ).toBe(false)
    expect(() => readManifest({ ...previous, leader_portraits: {} })).toThrow("unexpected field")
    expect(() => readManifest({ ...current, leader_portraits: null })).toThrow("expected object")
    expect(leaderPortraitFrame(previous, "printing", "face")).toBeUndefined()
    expect(leaderPortraitFrame(current, "other", "face")).toBeUndefined()
    expect(leaderPortraitFrame(current, "printing", "back")).toBeUndefined()
  })

  it("keeps the 84% override and moves each overflowing edge inside the card", () => {
    const frame = leaderPortraitFrame(current, "printing", "face")
    expect(frame?.width).toBeCloseTo(0.5 / 0.84, 7)
    expect(frame?.height).toBeCloseTo(0.357142 / 0.84, 7)
    expect(frame?.left).toBeCloseTo(1 - 0.5 / 0.84, 7)
    expect(frame?.top).toBeCloseTo(0.25 - 0.178571 / 0.84, 7)
  })

  it("centers on the head at 76% and only reduces an oversized square as a unit", () => {
    const head = {
      x_ppm: 500000,
      y_ppm: 250000,
      radius_x_ppm: 190000,
      radius_y_ppm: 95000,
      head_percent: 76,
    }
    const frame = (value: typeof head) =>
      leaderPortraitFrame({ leader_portraits: { p: { f: value } } }, "p", "f")
    expect(frame(head)).toEqual({ left: 0.25, top: 0.125, width: 0.5, height: 0.25 })
    expect(frame({ ...head, x_ppm: 0, y_ppm: 999999 })).toEqual({
      left: 0,
      top: 0.75,
      width: 0.5,
      height: 0.25,
    })
    expect(frame({ ...head, radius_x_ppm: 500000, radius_y_ppm: 250000 })).toEqual({
      left: 0,
      top: 0,
      width: 1,
      height: 0.5,
    })
  })
})
