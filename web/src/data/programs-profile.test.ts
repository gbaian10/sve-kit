// @vitest-environment node
import { describe, expect, it } from "vitest"

import { arrayValue, objectValue, stringValue } from "./format-v3/json"
import { isCompatible, readContainer, readManifest } from "./format-v3/reader"
import { v3Fixture } from "./v3-fixture"

describe("DSL program snapshot profile", () => {
  it("admits 4.1 only with the required DSL capability", () => {
    const previous = objectValue(v3Fixture("manifest.json"))
    const current = {
      ...previous,
      format_version: "4.1.0",
      required_capabilities: [
        ...arrayValue(previous["required_capabilities"] ?? null),
        "dsl-programs-v1",
      ].sort(),
    }
    expect(isCompatible(previous)).toBe(true)
    expect(isCompatible(current)).toBe(true)
    expect(readManifest(current).manifest).toEqual(current)
    expect(
      isCompatible({ ...current, required_capabilities: previous["required_capabilities"] ?? [] }),
    ).toBe(false)
    expect(() => readManifest({ ...current, format_version: "4.1.1" })).toThrow(
      "manifest admission rejected format_version=4.1.1 (supported profiles: 4.0.0, 4.1.0, 4.2.0): unregistered format profile",
    )
  })
  it("requires the 4.2 dependency capability", () => {
    const sample = objectValue(v3Fixture("programs-4.2.json"))
    const profile = objectValue(sample["manifest"])
    const previous = objectValue(v3Fixture("manifest.json"))
    const manifest = { ...previous, ...profile }
    expect(readManifest(manifest).manifest).toEqual(manifest)
    const oldCapabilities = arrayValue(profile["required_capabilities"]).filter(
      (capability) => capability !== "dsl-program-dependencies-v1",
    )
    expect(isCompatible({ ...manifest, required_capabilities: oldCapabilities })).toBe(false)
  })

  it("reports a retired manifest field with both versions and without its value", () => {
    const manifest = objectValue(v3Fixture("manifest.json"))
    expect(() => readManifest({ ...manifest, min_reader_version: "private-value" })).toThrow(
      /^shape: manifest \(format_version=4\.0\.0, data_version=preview-20260929T010203Z-0001\): unexpected field min_reader_version$/u,
    )
  })

  it("reports a missing manifest field and redacts a malformed data version", () => {
    const manifest = objectValue(v3Fixture("manifest.json"))
    delete manifest["files"]
    manifest["data_version"] = "private-value"
    expect(() => readManifest(manifest)).toThrow(
      /^shape: manifest \(format_version=4\.0\.0, data_version=unavailable\): missing field files$/u,
    )
  })

  it("judges admission before fields an unregistered format may have dropped", () => {
    const manifest = objectValue(v3Fixture("manifest.json"))
    delete manifest["files"]
    delete manifest["required_capabilities"]
    expect(() => readManifest({ ...manifest, format_version: "9.0.0" })).toThrow(
      /^unsupported-version: manifest admission rejected format_version=9\.0\.0 /u,
    )
    expect(() => readManifest(manifest)).toThrow(
      /^shape: manifest \(format_version=4\.0\.0, data_version=[^)]+\): missing field required_capabilities$/u,
    )
  })
})

describe("DSL profile tuple decoding", () => {
  it.each(["4.1.0", "4.2.0"])("decodes reused engine rows in profile %s", (version) => {
    const native = objectValue(v3Fixture("mentioned-by-native.json"))
    const manifest = objectValue(native["manifest"])
    const file = arrayValue(manifest["files"])
      .map((item) => objectValue(item))
      .find((item) => item["key"] === "engine/shared/family-family/0")
    if (!file) throw new Error("missing synthetic engine file")
    const value = objectValue(objectValue(native["payloads"])[stringValue(file["key"])])
    const fragments = readContainer(file, { ...value, format_version: "4.1.0" }, version)
    expect(fragments.find((fragment) => fragment.table === "card_mentioned_by")?.rows).toEqual([
      { card_id: "old_card", region: "jp", from_card_id: "card" },
    ])
  })
})
