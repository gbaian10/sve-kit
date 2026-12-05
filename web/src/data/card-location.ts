import type { LoadedSnapshot, SnapshotClient } from "./client"
import type { Row } from "./format-v3/decode"
import { SnapshotError } from "./format-v3/errors"
import { arrayValue, objectValue, stringValue } from "./format-v3/json"
import type { Fragment, PrintingLocation } from "./format-v3/reader"

/** A consumer can stop waiting while the snapshot client finishes another consumer's File read. */
function waitFor<T>(read: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const abort = () => {
      reject(new DOMException("card read cancelled", "AbortError"))
    }
    signal.addEventListener("abort", abort, { once: true })
    if (signal.aborted) abort()
    void read.then(resolve, reject).finally(() => {
      signal.removeEventListener("abort", abort)
    })
  })
}

export function atLocations(
  parts: readonly Fragment[],
  cardId: string,
  region: string,
  locations: readonly PrintingLocation[],
): Row[] {
  const rows = new Map<string, Map<number, Row>>()
  for (const part of parts) {
    if (part.table !== "printing" || part.value["partition"] !== "bootstrap") continue
    rows.set(
      part.file,
      new Map(
        part.rows
          .filter((row) => row["card_id"] === cardId && row["region"] === region)
          .map((row) => [
            row["int_id"] as number,
            { ...row, home_set_id: objectValue(part.value["owner"])["id"] ?? null },
          ]),
      ),
    )
  }
  return locations.map(({ file, intId, cardNo, cardNoState }) => {
    const row = rows.get(file)?.get(intId)
    if (!row || row["card_no"] !== cardNo || row["card_no_state"] !== cardNoState)
      throw new SnapshotError("shape", "printing row differs from its card location")
    return row
  })
}

/** Read a manifest's dependency closure with the caller's pinned File reader. */
export async function readCardFiles(
  client: SnapshotClient,
  source: LoadedSnapshot,
  keys: readonly string[],
  signal?: AbortSignal,
): Promise<Fragment[]> {
  const needed = new Set<string>()
  const add = (key: string) => {
    if (needed.has(key)) return
    const file = source.files.get(key)
    if (!file) throw new SnapshotError("payload-set", "missing card location target")
    if (file["purpose"] === "config") return
    needed.add(key)
    for (const ref of arrayValue(file["dependencies"])) add(stringValue(objectValue(ref)["key"]))
  }
  for (const key of keys) add(key)
  const present = source.bootstrap.filter((part) => needed.has(part.file))
  for (const part of present) needed.delete(part.file)
  signal?.throwIfAborted()
  const loading = Promise.all(
    [...needed].map((key) => client.fragments(key, undefined, source.manifestHash)),
  )
  const loaded = await (signal ? waitFor(loading, signal) : loading)
  signal?.throwIfAborted()
  return [...present, ...loaded.flat()]
}

/** Read only this card's regional bases; the common official link needs just the default row. */
export async function locateRegionalPrintings(
  client: SnapshotClient,
  source: LoadedSnapshot,
  cardId: string,
  region: "jp" | "en",
  signal: AbortSignal,
  mode: "official" | "all",
): Promise<{
  readonly card?: Row
  readonly printings: readonly Row[]
  readonly parts: readonly Fragment[]
}> {
  signal.throwIfAborted()
  if (!client.cardLocation) throw new SnapshotError("payload-set", "card locations unavailable")
  const position = await waitFor(client.cardLocation(source.manifestHash, region, cardId), signal)
  signal.throwIfAborted()
  if (!position?.printings.length) return { printings: [], parts: [] }

  const requested = new Set<string>()
  const parts: Fragment[] = []
  const read = async (keys: readonly string[]) => {
    for (const part of await readCardFiles(
      client,
      { ...source, bootstrap: [...source.bootstrap, ...parts] },
      keys,
      signal,
    )) {
      if (requested.has(part.identity)) continue
      requested.add(part.identity)
      parts.push(part)
    }
  }

  const defaults = position.printings.filter(
    ({ file }) => source.files.get(file)?.["purpose"] === "catalog",
  )
  const initial = mode === "official" ? defaults : position.printings
  await read([position.home, ...initial.map(({ file }) => file)])
  const card = parts
    .filter((part) => part.file === position.home && part.table === "card")
    .flatMap((part) => part.rows)
    .find((row) => row["id"] === cardId)
  if (!card) throw new SnapshotError("shape", "card row differs from its card location")
  let printings = atLocations(parts, cardId, region, initial)
  if (mode === "official") {
    const preferred = arrayValue(card["regions"])
      .map((value) => objectValue(value))
      .find((value) => value["region"] === region)?.["default_printing_id"]
    if (!printings.some((row) => row["id"] === preferred && row["catalog_state"] === "official")) {
      await read(position.printings.map(({ file }) => file))
      printings = atLocations(parts, cardId, region, position.printings)
    }
  }
  return { card, printings, parts }
}

/** Local catalog for comparison and its thumbnails, separate from the app's adopted catalog. */
export async function cardPrintingSnapshot(
  client: SnapshotClient,
  source: LoadedSnapshot,
  cardId: string,
  region: "jp" | "en",
  signal: AbortSignal,
): Promise<LoadedSnapshot> {
  const { parts } = await locateRegionalPrintings(client, source, cardId, region, signal, "all")
  return {
    ...source,
    region,
    printingReady: false,
    bootstrap: parts.flatMap((part) => {
      if (part.table === "card_locator") return []
      if (part.table === "card")
        return [{ ...part, rows: part.rows.filter((row) => row["id"] === cardId) }]
      if (part.table === "face" || part.table === "printing")
        return [{ ...part, rows: part.rows.filter((row) => row["card_id"] === cardId) }]
      return [part]
    }),
  }
}

/** References need each target's representative catalog row, even across set families. */
export async function cardReferenceSnapshot(
  client: SnapshotClient,
  source: LoadedSnapshot,
  ids: readonly string[],
  region: "jp" | "en",
): Promise<LoadedSnapshot> {
  if (!source.cardOnly || !client.cardLocations || ids.length === 0) return source
  const present = new Set(
    source.bootstrap
      .filter((part) => part.table === "card" && part.value["region"] === region)
      .flatMap((part) => part.rows.map((row) => row["id"])),
  )
  const missing = ids.filter((id) => !present.has(id))
  if (missing.length === 0) return source
  const locations = await client.cardLocations(source.manifestHash, region)
  const keys = missing.flatMap((id) => {
    const position = locations.get(id)
    return position?.printings.length ? [position.home] : []
  })
  const parts = await readCardFiles(client, source, keys)
  const identities = new Set(source.bootstrap.map((part) => part.identity))
  const additions = parts.filter((part) => !identities.has(part.identity))
  return additions.length ? { ...source, bootstrap: [...source.bootstrap, ...additions] } : source
}
