import {
  CardRouteError,
  resolveRoute,
  type RouteAlias,
  routeFold,
  type RoutePrinting,
} from "../domain/cardRoute"
import type { Region } from "../domain/search"
import { atLocations, readCardFiles } from "./card-location"
import { type Catalog, catalogOf, preparePrintingOverlay } from "./catalog"
import type { LoadedSnapshot, SnapshotClient } from "./client"
import { arrayValue, type JsonObject, stringValue } from "./format-v3/json"
import { type Fragment, mergedRows } from "./format-v3/reader"
import { createLocator, homeSetOwner } from "./locator"

export interface CardRouteInput {
  readonly namespace: "official" | "provisional"
  readonly key: string
  readonly edition?: Region
  readonly hint?: Omit<RoutePrinting, "cardNo" | "cardNoState" | "intId">
}
export interface LocatedCard {
  readonly printing: RoutePrinting
  readonly catalog: Catalog
  readonly snapshot: LoadedSnapshot
}
const routingTables = new Set(["card_route_alias", "route_override"])
const includesTable = (file: JsonObject, tables: ReadonlySet<string>) =>
  arrayValue(file["row_counts"]).some((count) => tables.has(stringValue(arrayValue(count)[0])))

function routePrinting(card: JsonObject, row: JsonObject): RoutePrinting {
  return {
    id: stringValue(row["id"]),
    cardId: stringValue(card["id"]),
    cardOwner: stringValue(card["home_set_id"]),
    printingOwner: stringValue(row["home_set_id"]),
    region: stringValue(row["region"]) as Region,
    cardNo: stringValue(row["card_no"]),
    cardNoState: typeof row["card_no_state"] === "string" ? row["card_no_state"] : "official",
    ...(typeof row["int_id"] === "number" ? { intId: row["int_id"] } : {}),
  }
}

function record(snapshot: LoadedSnapshot, id: string): RoutePrinting | undefined {
  const index = catalogOf(snapshot).index
  const row = index.printing(id)
  const card = row ? index.card(stringValue(row["card_id"])) : undefined
  return row && card ? routePrinting(card, row) : undefined
}

function records(snapshot: LoadedSnapshot): RoutePrinting[] {
  const { index } = catalogOf(snapshot)
  return index.cards.flatMap((card) =>
    index.printingsOf(stringValue(card["id"])).map((row) => routePrinting(card, row)),
  )
}

async function routing(client: SnapshotClient, source: LoadedSnapshot) {
  const parts = (
    await Promise.all(
      [...source.files]
        .filter(([, file]) => includesTable(file, routingTables))
        .map(([key]) => client.fragments(key, undefined, source.manifestHash)),
    )
  ).flat()
  const aliases: RouteAlias[] = mergedRows(parts, "card_route_alias").map((row) => ({
    namespace: stringValue(row["namespace"]),
    oldKey: stringValue(row["old_key"]),
    targetNamespace: stringValue(row["target_namespace"]),
    targetKey: stringValue(row["target_key"]),
  }))
  const overrides = new Map(
    mergedRows(parts, "route_override").map((row) => [
      stringValue(row["route_key"]),
      stringValue(row["printing_id"]),
    ]),
  )
  return { aliases, overrides }
}

async function locateProjectedCard(
  client: SnapshotClient,
  source: LoadedSnapshot,
  input: CardRouteInput,
): Promise<LocatedCard> {
  const readLocations = client.cardLocations
  if (!readLocations) throw new CardRouteError("reference", "card locations unavailable")
  const edition = input.edition ?? source.region ?? "jp"
  const [{ aliases, overrides }, initial] = await Promise.all([
    routing(client, source),
    readLocations(source.manifestHash, edition),
  ])
  const keys = [{ namespace: input.namespace as string, key: input.key }]
  for (const { namespace, key } of keys) {
    const alias = aliases.find((a) => a.namespace === namespace && a.oldKey === key)
    if (
      !alias ||
      keys.some((k) => k.namespace === alias.targetNamespace && k.key === alias.targetKey)
    )
      break
    keys.push({ namespace: alias.targetNamespace, key: alias.targetKey })
  }
  const match = async (region: Region, locations: Awaited<ReturnType<typeof readLocations>>) => {
    const candidates = [...locations].flatMap(([id, location]) => {
      const printings = location.printings.filter((p) =>
        keys.some(({ namespace, key }) =>
          namespace === "provisional"
            ? String(p.intId) === key
            : p.cardNoState === "official" && routeFold(p.cardNo) === routeFold(key),
        ),
      )
      return printings.length ? [{ id, home: location.home, printings }] : []
    })
    const parts = await readCardFiles(
      client,
      source,
      candidates.flatMap(({ home, printings }) => [home, ...printings.map((p) => p.file)]),
    )
    const rows = candidates.flatMap(({ id, home, printings }) => {
      const card = parts
        .find((part) => part.file === home && part.table === "card")
        ?.rows.find((row) => row["id"] === id)
      if (!card) throw new CardRouteError("reference", "card location has no card row")
      return atLocations(parts, id, region, printings).map((row) => routePrinting(card, row))
    })
    return { printing: resolveRoute(input, rows, aliases, overrides), parts }
  }
  let region = edition
  let result: { printing: RoutePrinting; parts: Fragment[] }
  try {
    result = await match(region, initial)
  } catch (error) {
    if (!retryInOtherEdition(error)) throw error
    region = edition === "jp" ? "en" : "jp"
    try {
      result = await match(region, await readLocations(source.manifestHash, region))
    } catch (failure) {
      if (failure instanceof CardRouteError && failure.kind === "target-not-found")
        throw new CardRouteError("reference", failure.message)
      throw failure
    }
  }
  const snapshot = { ...source, region, bootstrap: result.parts }
  const catalog = catalogOf(snapshot)
  if (!catalog.summary(result.printing.id))
    throw new CardRouteError("reference", "card printing reference is missing")
  return { printing: result.printing, catalog, snapshot }
}

const retryInOtherEdition = (error: unknown) =>
  error instanceof CardRouteError &&
  ["not-found", "target-not-found", "needs-update"].includes(error.kind)

/** Uses the existing catalog locators; a non-default printing is loaded from its own owner. */
export async function locateCard(
  client: SnapshotClient,
  input: CardRouteInput,
): Promise<LocatedCard> {
  const available = client.snapshot()
  if (available?.cardOnly) return locateProjectedCard(client, available, input)
  const edition = input.edition ?? input.hint?.region
  await (edition ? (client.selectRegion?.(edition) ?? client.load()) : client.load())
  const initial = client.snapshot()
  if (!initial) throw new CardRouteError("reference", "card snapshot is unavailable")
  if (initial.cardOnly) return locateProjectedCard(client, initial, input)
  let snapshot: LoadedSnapshot = initial
  const { aliases, overrides } = input.hint
    ? { aliases: [], overrides: new Map<string, string>() }
    : await routing(client, snapshot)
  const supplement = async (keys: readonly string[]): Promise<void> => {
    const parts = (await Promise.all(keys.map((key) => client.fragments(key)))).flat()
    if (client.snapshot()?.manifestHash !== snapshot.manifestHash)
      throw new CardRouteError("reference", "snapshot changed while opening card")
    const present = new Set(snapshot.bootstrap.map((f) => f.identity))
    const additions = parts.filter((f) => !present.has(f.identity))
    const previous = snapshot
    snapshot = {
      ...snapshot,
      bootstrap: [...snapshot.bootstrap, ...additions],
    }
    preparePrintingOverlay(snapshot, previous, additions)
  }
  // Only the requested key and its own alias chain can name the card; other aliases stay unloaded.
  const keys = [input.key]
  for (let key = input.key; ;) {
    const alias = aliases.find((a) => a.namespace === "official" && a.oldKey === key)
    if (!alias || alias.targetNamespace !== "official" || keys.includes(alias.targetKey)) break
    keys.push(alias.targetKey)
    key = alias.targetKey
  }
  // Locator triples omit card_no_state and int_id, so candidates are completed from their owners.
  const prepare = async (): Promise<void> => {
    const region = snapshot.region ?? "jp"
    if (input.namespace === "provisional") {
      await supplement(
        [...snapshot.files]
          .filter(([, file]) => file["purpose"] === "print" && file["region"] === region)
          .map(([key]) => key),
      )
      return
    }
    const locate = createLocator(snapshot.files)
    const files = new Set<string>()
    const hinted = input.hint ? record(snapshot, input.hint.id) : undefined
    for (const candidate of hinted ? [hinted] : records(snapshot)) {
      if (
        candidate.intId !== undefined ||
        !keys.some((key) => routeFold(key) === routeFold(candidate.cardNo))
      )
        continue
      const key = locate({
        table: "printing",
        owner: homeSetOwner(candidate.printingOwner),
        entityKey: [candidate.id],
        region: candidate.region,
        partition: "bootstrap",
        purpose: "print",
      })
      if (!key) throw new CardRouteError("reference", "printing owner file is missing")
      files.add(key)
    }
    await supplement([...files])
  }
  await prepare()
  let printing: RoutePrinting
  try {
    if (input.hint) {
      const hinted = record(snapshot, input.hint.id)
      if (
        !hinted ||
        (input.namespace === "official"
          ? hinted.cardNo !== input.key
          : String(hinted.intId) !== input.key)
      ) {
        // History state can outlive a data update that renumbered the card; the URL key decides.
        const { hint: _stale, ...cold } = input
        return await locateCard(client, cold)
      }
      printing = hinted
    } else printing = resolveRoute(input, records(snapshot), aliases, overrides)
  } catch (error) {
    if (!retryInOtherEdition(error) || input.hint) throw error
    const other = snapshot.region === "en" ? "jp" : "en"
    await client.selectRegion?.(other)
    const next = client.snapshot()
    if (!next || next.manifestHash !== snapshot.manifestHash)
      throw new CardRouteError("reference", "route lookup changed snapshot")
    snapshot = next
    await prepare()
    try {
      printing = resolveRoute(input, records(snapshot), aliases, overrides)
    } catch (error) {
      if (error instanceof CardRouteError && error.kind === "target-not-found")
        throw new CardRouteError("reference", error.message)
      throw error
    }
  }
  if (
    input.hint &&
    (input.hint.id !== printing.id ||
      input.hint.cardId !== printing.cardId ||
      input.hint.cardOwner !== printing.cardOwner ||
      input.hint.printingOwner !== printing.printingOwner ||
      input.hint.region !== printing.region)
  )
    throw new CardRouteError("reference", "navigation owner does not match card")
  const locate = createLocator(snapshot.files)
  const key = locate({
    table: "printing",
    owner: homeSetOwner(printing.printingOwner),
    entityKey: [printing.id],
    region: printing.region,
    partition: "bootstrap",
    purpose: "print",
  })
  const row = catalogOf(snapshot).index.printing(printing.id)
  if (typeof row?.["int_id"] !== "number") {
    if (!key) throw new CardRouteError("reference", "printing owner file is missing")
    await supplement([key])
  }
  const catalog = catalogOf(snapshot)
  const full = record(snapshot, printing.id)
  if (!full || full.intId === undefined || !catalog.summary(full.id))
    throw new CardRouteError("reference", "card printing reference is missing")
  if (input.namespace === "official" && full.cardNoState !== "official")
    throw new CardRouteError("not-found", "provisional labels do not identify official routes")
  return { printing: full, catalog, snapshot }
}
