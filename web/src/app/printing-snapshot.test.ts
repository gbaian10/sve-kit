// @vitest-environment node
import { expect, it, vi } from "vitest"

import { buildSnapshot } from "../../scripts/fixture/build"
import { arrayValue, cardPrintings, catalogOf, locateCard, stringValue } from "../data"
import { createSnapshotClient } from "../data/client"
import { memoryCache } from "../test-utils/cache"
import { compareAsStrings } from "../test-utils/compare"
import { relatedPrintings } from "./printing-snapshot"

const built = await buildSnapshot({ encodeImage: () => Promise.resolve(new Uint8Array([1])) })

it.each([
  ["jp", false],
  ["en", true],
] as const)(
  "matches a full rebuild for official links and related printings from the %s edition",
  async (region, comparisonFirst) => {
    const client = createSnapshotClient("/cdn", {
      cacheStorage: memoryCache(),
      region,
      fetch: (url) => {
        const bytes = built.files.get(url.slice("/cdn/".length))
        return Promise.resolve(
          bytes ? new Response(bytes.slice().buffer) : new Response(null, { status: 404 }),
        )
      },
    })
    const compare = () =>
      client.catalog?.(region === "jp" ? "en" : "jp", new AbortController().signal)
    const prefetched = comparisonFirst ? await compare() : undefined
    const located = await locateCard(client, {
      namespace: "official",
      key: region === "jp" ? "BP01-002" : "BP01EN-002",
      edition: region,
    })
    const comparison = prefetched ?? (await compare())
    if (!comparison) throw new Error("comparison did not load")
    const pinned = {
      ...client,
      snapshot: () => located.snapshot,
      fragments: vi.fn(client.fragments),
    }
    const printing = await cardPrintings(pinned, comparison, "c:bp01-002", ["jp", "en"])
    const related = await relatedPrintings(
      pinned,
      comparison,
      ["c:bp01-002", "c:sd01-002"],
      ["jp", "en"],
    )
    expect(pinned.snapshot()).toBe(located.snapshot)
    const supplemented = related.client.snapshot()
    if (!supplemented) throw new Error("related snapshot did not load")

    const allPrints = (
      await Promise.all(
        [...comparison.files]
          .filter(([, file]) => file["purpose"] === "print" && file["region"] !== null)
          .map(([key]) => client.fragments(key)),
      )
    ).flat()
    const all = new Map(
      [...comparison.bootstrap, ...located.snapshot.bootstrap, ...allPrints].map((part) => [
        part.identity,
        part,
      ]),
    )
    const rebuilt = catalogOf({ ...comparison, bootstrap: [...all.values()] })
    expect(new Set(supplemented.bootstrap.map((part) => part.identity)).size).toBe(
      supplemented.bootstrap.length,
    )
    const requestedOwners = new Set(
      pinned.fragments.mock.calls.flatMap(([key]) => {
        const file = comparison.files.get(key)
        expect(file?.["purpose"]).toBe("print")
        return arrayValue(file?.["row_counts"])
          .map((raw) => arrayValue(raw))
          .filter(([table]) => table === "printing")
          .map(([, , owner]) => owner)
      }),
    )
    expect(requestedOwners).toEqual(new Set(["set:bp01", "set:sd01"]))
    for (const [cardId, expected, catalogs] of [
      [
        "c:bp01-002",
        ["p:bp01-002", "p:bp01-002-alt", "p:bp01-002-en"],
        [printing, related.catalog],
      ],
      ["c:sd01-002", ["p:sd01-002", "p:sd01-002-bp", "p:sd01-002-en"], [related.catalog]],
    ] as const) {
      const rows = rebuilt.index.printingsOf(cardId)
      expect(rows.map((row) => row["id"]).sort(compareAsStrings)).toEqual(expected)
      for (const actual of catalogs) {
        expect(actual.index.cards).toBe(printing.index.cards)
        if (!comparisonFirst) expect(actual.index.cards).toBe(catalogOf(comparison).index.cards)
        expect(actual.index.printingsOf(cardId)).toEqual(rows)
        for (const row of rows) {
          const id = stringValue(row["id"])
          expect(actual.summary(id)).toEqual(rebuilt.summary(id))
        }
      }
    }
  },
)
