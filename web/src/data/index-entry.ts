import { fail, SnapshotError } from "./format-v3/errors"
import {
  canonicalText,
  type JsonObject,
  type JsonValue,
  objectValue,
  stringValue,
} from "./format-v3/json"
import { incompatibility } from "./format-v3/reader"
import { SUPPORTED_PROFILES } from "./format-v3/schema"

// An index entry must agree with its manifest on these fields (format §4.1).
const ENTRY_FIELDS = [
  "data_version",
  "published_at",
  "format_version",
  "required_capabilities",
  "engine_support_target",
] as const
const ENTRY_KEYS = new Set<string>([...ENTRY_FIELDS, "manifest_path", "manifest_sha256"])
const INDEX_FORMAT = 2

function indexEntry(value: JsonValue | undefined): JsonObject {
  const entry = objectValue(value)
  const keys = Object.keys(entry)
  if (keys.length !== ENTRY_KEYS.size || keys.some((key) => !ENTRY_KEYS.has(key)))
    fail("shape", "version index entry has invalid fields")
  return entry
}

export function requireIndexFormat(index: JsonObject): void {
  const format = index["index_format"]
  if (format === INDEX_FORMAT) return
  const supported = `supported index_format=${String(INDEX_FORMAT)}; profiles: ${SUPPORTED_PROFILES}`
  if (typeof format === "number" && Number.isInteger(format) && format > INDEX_FORMAT)
    fail(
      "unsupported-version",
      `unsupported public version index: index_format=${String(format)} (${supported})`,
    )
  fail(
    "shape",
    `invalid public version index: index_format=${format === undefined ? "missing" : typeof format === "object" && format !== null ? "non-scalar" : String(format).slice(0, 40)} (${supported})`,
  )
}

/** The manifest fields an index entry repeats, for stored records that stand in for the manifest. */
export function entryFields(manifest: JsonObject): JsonObject {
  return Object.fromEntries(ENTRY_FIELDS.map((field) => [field, manifest[field] ?? null]))
}

/**
 * The mutable index and the immutable manifest it names come from separate CDN objects; a few
 * small comparisons catch an edge that serves them out of step.
 */
export function checkEntry(entry: JsonObject, manifest: JsonObject): void {
  for (const field of ENTRY_FIELDS)
    if (canonicalText(entry[field] ?? null) !== canonicalText(manifest[field] ?? null))
      throw new SnapshotError("blob-integrity", "index entry differs from its manifest")
}

/** current and previous are two different versions in publication order. */
export function indexEntries(index: JsonObject): {
  current: JsonObject
  previous: JsonObject | null
} {
  const current = indexEntry(index["current"])
  const previous = index["previous"] === null ? null : indexEntry(index["previous"])
  if (
    previous &&
    (current["data_version"] === previous["data_version"] ||
      stringValue(current["published_at"]) < stringValue(previous["published_at"]))
  )
    throw new SnapshotError("blob-integrity", "invalid current/previous ordering")
  return { current, previous }
}

/** Use the first admitted entry without fetching the other manifest. */
export function chooseIndexEntry({ current, previous }: ReturnType<typeof indexEntries>): {
  chosen: JsonObject
  source: "current" | "previous"
} {
  const rejected: string[] = []
  for (const [source, candidate] of [
    ["current", current],
    ["previous", previous],
  ] as const) {
    if (!candidate) continue
    const reason = incompatibility(candidate)
    if (!reason) return { chosen: candidate, source }
    rejected.push(`${source}: ${reason}`)
  }
  fail(
    "unsupported-version",
    `index admission rejected (index_format=${String(INDEX_FORMAT)}): ${rejected.join("; ")}`,
  )
}
