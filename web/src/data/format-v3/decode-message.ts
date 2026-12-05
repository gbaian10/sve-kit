import { catalogWork } from "../catalog-timing"
import { type JsonObject, objectValue, parseJson } from "./json"
import {
  CARD_LOCATION_PURPOSE,
  type CardLocation,
  type Fragment,
  readCardLocations,
  readContainer,
  readManifest,
} from "./reader"

export type DecodeRequest =
  | { readonly kind: "manifest"; readonly bytes: Uint8Array }
  | {
      readonly kind: "file"
      readonly bytes: Uint8Array
      readonly file: JsonObject
      readonly version: string
    }
export type DecodeResult =
  | {
      readonly kind: "manifest"
      readonly manifest: JsonObject
      readonly files: Map<string, JsonObject>
    }
  | { readonly kind: "config"; readonly value: JsonObject }
  | { readonly kind: "card-locations"; readonly cards: Map<string, CardLocation> }
  | { readonly kind: "fragments"; readonly fragments: readonly Fragment[] }

/** Decodes published bytes after their caller has verified the content hash. */
export function decodeMessage(request: DecodeRequest): DecodeResult {
  const background =
    request.kind === "file" &&
    (request.file["purpose"] === "print" || request.file["purpose"] === "product")
  return catalogWork(`${background ? "background:" : ""}decode:${request.kind}`, () =>
    decode(request),
  )
}

function decode(request: DecodeRequest): DecodeResult {
  if (request.kind === "manifest")
    return { kind: "manifest", ...readManifest(parseJson(request.bytes)) }
  const value = objectValue(parseJson(request.bytes))
  if (request.file["purpose"] === CARD_LOCATION_PURPOSE) {
    return {
      kind: "card-locations",
      cards: readCardLocations(value, request.file, request.version),
    }
  }
  if (request.file["role"] === "config") {
    return { kind: "config", value }
  }
  const fragments = readContainer(request.file, value, request.version)
  return { kind: "fragments", fragments }
}
