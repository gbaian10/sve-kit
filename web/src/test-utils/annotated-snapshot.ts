import fixtureJson from "../../../tests/fixtures/snapshot-contract/v3/annotated-native.json"
import { canonicalText, type JsonObject, objectValue, stringValue } from "../data"
import { sharedAnnotatedTextResolver } from "../data/annotated-text"
import { createSnapshotClient } from "../data/client"

const canonical = (value: Parameters<typeof canonicalText>[0]) =>
  new TextEncoder().encode(canonicalText(value))

export async function annotatedOrigin(input: JsonObject = fixtureJson, region: "jp" | "en" = "jp") {
  const fixture = objectValue(input)
  const manifest = objectValue(fixture["manifest"])
  const payloads = new Map(
    Object.entries(objectValue(fixture["payloads"])).map(([key, value]) => [key, canonical(value)]),
  )
  const files = new Map(
    (manifest["files"] as JsonObject[]).map((file) => [
      stringValue(file["path"]),
      payloads.get(stringValue(file["key"])) ?? new Uint8Array(),
    ]),
  )
  const raw = canonical(manifest)
  const hash = `sha256:${Array.from(
    new Uint8Array(await crypto.subtle.digest("SHA-256", raw)),
    (byte) => byte.toString(16).padStart(2, "0"),
  ).join("")}`
  const path = `snapshots/manifests/${hash.slice(7)}.json`
  files.set(path, raw)
  files.set(
    "snapshots/preview/current.json",
    canonical({ manifest_path: path, manifest_sha256: hash }),
  )
  const requests: string[] = []
  const client = createSnapshotClient("/cdn", {
    entry: "preview",
    region,
    fetch: (url) => {
      const path = url.slice("/cdn/".length)
      requests.push(path)
      const bytes = files.get(path)
      return Promise.resolve(
        bytes ? new Response(bytes.slice().buffer) : new Response(null, { status: 404 }),
      )
    },
  })
  return { fixture, manifest, payloads, client, requests }
}

export function isolatedAnnotatedTextResolver(
  client: Parameters<typeof sharedAnnotatedTextResolver>[0],
  cardId?: string,
) {
  const snapshots = new WeakMap<object, object>()
  return sharedAnnotatedTextResolver(
    {
      ...client,
      snapshot: () => {
        const current = client.snapshot()
        if (!current) return null
        let isolated = snapshots.get(current)
        if (!isolated) {
          isolated = { ...current }
          snapshots.set(current, isolated)
        }
        return isolated as typeof current
      },
    },
    cardId,
  )
}
