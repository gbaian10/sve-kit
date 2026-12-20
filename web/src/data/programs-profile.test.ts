// @vitest-environment node
import { readFileSync } from "node:fs"

import { describe, expect, it } from "vitest"

import { compareAsStrings } from "../test-utils/compare"
import { decodeMessage } from "./format-v3/decode-message"
import { arrayValue, canonical, objectValue, parseJson, stringValue } from "./format-v3/json"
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
      ].sort(compareAsStrings),
    }
    expect(isCompatible(previous)).toBe(true)
    expect(isCompatible(current)).toBe(true)
    expect(readManifest(current).manifest).toEqual(current)
    expect(
      isCompatible({ ...current, required_capabilities: previous["required_capabilities"] ?? [] }),
    ).toBe(false)
    expect(() => readManifest({ ...current, format_version: "4.1.1" })).toThrow(
      "manifest admission rejected format_version=4.1.1 (supported profiles: 4.0.0, 4.1.0, 4.2.0, 4.3.0): unregistered format profile",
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
  it.each(["4.1.0", "4.2.0", "4.3.0"])("decodes reused engine rows in profile %s", (version) => {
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

describe("card location payload profiles", () => {
  it.each([
    ["4.0.0", "v3"],
    ["4.1.0", "v4"],
    ["4.2.0", "v5"],
    ["4.3.0", "v6"],
  ])("reads the published text envelope for %s", (version, resource) => {
    const schema = objectValue(
      parseJson(
        readFileSync(
          new URL(
            `../../../carddb/src/sve_carddb/contracts/schema/${resource}/contract.schema.json`,
            import.meta.url,
          ),
        ),
      ),
    )
    const formatVersion = stringValue(objectValue(objectValue(schema["$defs"])["Format"])["const"])
    const snapshot = objectValue(objectValue(v3Fixture("language-matrix.json"))["snapshot"])
    const manifest = objectValue(snapshot["manifest"])
    const file = arrayValue(manifest["files"])
      .map((raw) => objectValue(raw))
      .find((candidate) => candidate["purpose"] === "card-location" && candidate["region"] === "en")
    if (!file) throw new Error("missing EN location file in the golden")
    const value = objectValue(objectValue(snapshot["payloads"])[stringValue(file["key"])])
    const decoded = decodeMessage({
      kind: "file",
      file,
      version,
      bytes: canonical({ ...value, format_version: formatVersion }),
    })
    if (decoded.kind !== "card-locations") throw new Error("expected card locations")
    expect(decoded.cards.get("matrix-card:available")).toEqual({
      home: "catalog/en/family-BP02/0",
      printings: [
        {
          file: "catalog/en/family-BP02/0",
          intId: 90001,
          cardNo: "SYNTH-001EN",
          cardNoState: "official",
        },
      ],
    })
  })
})
