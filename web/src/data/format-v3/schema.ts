import contract from "../../../../carddb/src/sve_carddb/contracts/schema/v3/contract.schema.json"
import { fail } from "./errors"
import { arrayValue, type JsonObject, type JsonValue, objectValue, stringValue } from "./json"

// Profiles 4.0 through 4.2 share tuple descriptors; programs are a separate attachment.
const schemaRoot: JsonObject = objectValue(contract)
const definitions = objectValue(schemaRoot["$defs"])

interface ReaderDefinition {
  "x-columns"?: JsonValue
  "x-types"?: JsonValue
  "x-primary-key"?: JsonValue
  "x-fragments"?: JsonValue
  properties?: JsonValue
  pattern?: JsonValue
}

const CAPABILITIES: readonly string[] = [
  "column-partition-v1",
  "fragment-container-v1",
  "image-entity-buckets-v1",
  "rules-name-on-demand-v1",
  "digital-same-name-links-v1",
  "image-id-url-v1",
  "jp-source-translation-v1",
  "public-annotation-v1",
]

const FORMAT_PROFILES = new Map([
  ["4.0.0", CAPABILITIES],
  ["4.1.0", [...CAPABILITIES, "dsl-programs-v1"]],
  ["4.2.0", [...CAPABILITIES, "dsl-programs-v1", "dsl-program-dependencies-v1"]],
])
export const SUPPORTED_PROFILES = [...FORMAT_PROFILES.keys()].join(", ")
export function profileCapabilities(version: string): readonly string[] | undefined {
  return FORMAT_PROFILES.get(version)
}

export function definition(name: string, version = "4.0.0"): ReaderDefinition {
  if (!profileCapabilities(version)) fail("unsupported-version", "unsupported schema profile")
  const value = definitions[name]
  if (value === undefined) throw new Error(`unknown schema definition ${name}`)
  return objectValue(value)
}

function strings(value: JsonValue): string[] {
  return arrayValue(value).map((item) => stringValue(item))
}

/** The immutable column order of a row or nested tuple. */
export function columns(name: string, version = "4.0.0"): string[] {
  return strings(definition(name, version)["x-columns"] ?? null)
}

/** A fragment's fixed row type, e.g. printing + detail -> printing_detail. */
export function rowType(table: string, partition: string, version = "4.0.0"): string {
  const mapping = objectValue(definition("Container", version)["x-fragments"] ?? null)
  return stringValue(objectValue(mapping[table] ?? null)[partition] ?? null)
}

export function primaryKey(table: string): string[] {
  return strings(definition(table)["x-primary-key"] ?? null)
}

function references(kind: JsonObject, into: Set<string>, version: string): void {
  const ref = kind["ref"]
  if (typeof ref === "string") {
    into.add(ref)
    for (const name of requiredTypes(ref, version)) into.add(name)
    return
  }
  for (const key of ["array", "nullable"]) {
    const inner = kind[key]
    if (inner !== undefined) references(objectValue(inner), into, version)
  }
}

/** Every nested descriptor a row type needs, from the fixed acyclic schema. */
function requiredTypes(name: string, version = "4.0.0"): Set<string> {
  const result = new Set<string>()
  for (const item of arrayValue(definition(name, version)["x-types"] ?? null))
    references(objectValue(item), result, version)
  return result
}
