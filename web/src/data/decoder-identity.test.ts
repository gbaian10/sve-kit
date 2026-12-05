// @vitest-environment node
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs"
import { readFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { pathToFileURL } from "node:url"
import { runInNewContext } from "node:vm"

import { build, createServer } from "vite"
import { expect, it } from "vitest"

import { decoderIdentityPlugins, readerSchemaPlugin } from "../../scripts/decoder-identity"
import { DEFAULT_QUERY } from "../domain/query/model"
import { memoryCache } from "../test-utils/cache"
import type { Fetcher } from "./cdn"
import type { createSnapshotClient } from "./client"
import type { SearchEngine } from "./search/engine"
import type { SearchEvent } from "./search/messages"

const web = path.resolve(import.meta.dirname, "../..")
const schemaPath = "carddb/src/sve_carddb/contracts/schema/v3/contract.schema.json"
const entries = { snapshot: "src/data/client.ts", search: "src/data/search/session.ts" }
const base = "https://cache.test/cdn"
const fixture: Fetcher = async (url) => {
  const data = await readFile(path.join(web, "fixtures/snapshot", url.slice(base.length + 1)))
  return new Response(new Uint8Array(data))
}

function sourceTree() {
  const temporary = mkdtempSync(path.join(tmpdir(), "decoder-identity-"))
  const root = path.join(temporary, "web")
  const schemaFile = path.join(temporary, schemaPath)
  mkdirSync(path.dirname(schemaFile), { recursive: true })
  cpSync(path.resolve(web, "..", schemaPath), schemaFile)
  for (const directory of ["data", "domain"])
    cpSync(path.join(web, "src", directory), path.join(root, "src", directory), { recursive: true })
  cpSync(path.join(web, "tsconfig.base.json"), path.join(root, "tsconfig.base.json"))
  symlinkSync(path.join(web, "node_modules"), path.join(root, "node_modules"), "dir")
  const decoderIds = (defineKeys: readonly string[] = []) =>
    decoderIdentityPlugins({
      root,
      entries,
      inputs: ["tsconfig.base.json"],
      schemaFile,
      defineKeys,
    })
  const write = (file: string, source: string) => {
    writeFileSync(path.join(root, file), source)
  }
  const replace = (file: string, before: string, after: string) => {
    const source = readFileSync(path.join(root, file), "utf8")
    if (!source.includes(before)) throw new Error(`Missing fixture target in ${file}`)
    write(file, source.replace(before, after))
  }
  return {
    root,
    schemaFile,
    decoderIds,
    write,
    replace,
    dispose: () => {
      rmSync(temporary, { recursive: true, force: true })
    },
  }
}

type Probe = {
  readonly createSnapshotClient: typeof createSnapshotClient
  readonly SearchEngine: typeof SearchEngine
  readonly cardCount: (client: ReturnType<typeof createSnapshotClient>) => number
  readonly uiLabel: string
}

async function load(probe: Probe, cacheStorage: CacheStorage) {
  const client = probe.createSnapshotClient(base, { fetch: fixture, cacheStorage })
  let bootstrap = false
  const unsubscribe = client.subscribe(() => {
    const status = client.status()
    if (status.state === "loading" && status.phase === "bootstrap") bootstrap = true
  })
  const events: SearchEvent[] = []
  const search = new probe.SearchEngine((event) => events.push(event), {
    fetch: fixture,
    cacheStorage,
  })
  await Promise.all([
    client.load(),
    search.handle({ kind: "load", base, generation: 1, edition: "jp", entry: "index" }),
  ])
  unsubscribe()
  expect(client.status().state).toBe("ready")
  const index = events.findLast((event) => event.kind === "ready" && event.searchReady !== false)
  if (index?.kind !== "ready") throw new Error("Search index did not become ready")
  expect(client.snapshot()?.manifestHash).toBe(index.manifestHash)
  await search.handle({
    kind: "view",
    generation: 1,
    channelId: 1,
    queryId: 1,
    remember: true,
    query: { edition: "jp", state: { ...DEFAULT_QUERY, sort: "no" }, limit: 60 },
  })
  const result = events.findLast((event) => event.kind === "view-result")
  if (!result) throw new Error("No view result")
  return {
    bootstrap,
    restored: index.metrics.restored,
    restoredView: events.some((event) => event.kind === "ready" && event.searchReady === false),
    cardCount: probe.cardCount(client),
    printings: result.view.page.items.map((item) => item.printingId),
  }
}

it("shares verified records across builds and refreshes changed decoders and views", async () => {
  const tree = sourceTree()
  const storage = memoryCache()
  const buildApp = async (directory: string) => {
    const { app, worker } = tree.decoderIds()
    await build({
      configFile: false,
      root: tree.root,
      logLevel: "silent",
      plugins: [app, readerSchemaPlugin(tree.schemaFile)],
      worker: { plugins: () => [worker(), readerSchemaPlugin(tree.schemaFile)] },
      build: {
        outDir: directory,
        rolldownOptions: {
          input: path.join(tree.root, "probe.ts"),
          preserveEntrySignatures: "strict",
          output: { entryFileNames: "probe.mjs" },
        },
      },
    })
    return (await import(
      /* @vite-ignore */ pathToFileURL(path.join(tree.root, directory, "probe.mjs")).href
    )) as Probe
  }
  try {
    tree.write(
      "probe.ts",
      `
      export { createSnapshotClient } from "./src/data/client"
      export { SearchEngine } from "./src/data/search/engine"
      import { catalogOf } from "./src/data/catalog"
      export const cardCount = (client) => catalogOf(client.snapshot()).entries.length
      export const uiLabel = "Before"
    `,
    )
    const original = await load(await buildApp("original"), storage)
    expect(original).toMatchObject({ bootstrap: true, restored: false, restoredView: false })
    expect(original.cardCount).toBeGreaterThan(0)
    expect(original.printings.length).toBeGreaterThan(1)
    for (const kind of [
      "snapshot",
      "search-index",
      "search-selection",
      "search-view",
      "search-view-selection",
    ]) {
      const records = await storage.open(`sve-${kind}:${encodeURIComponent(base)}`)
      const selection = kind === "snapshot" ? 2 : 1
      await expect.poll(async () => (await records.keys()).length).toBeGreaterThanOrEqual(selection)
    }

    tree.replace("probe.ts", 'uiLabel = "Before"', 'uiLabel = "After"')
    const ui = await buildApp("ui")
    expect(ui.uiLabel).toBe("After")
    expect(await load(ui, storage)).toEqual({
      ...original,
      bootstrap: false,
      restored: true,
      restoredView: true,
    })

    tree.replace("src/data/format-v3/decode.ts", "return row", "return { ...row }")
    expect(await load(await buildApp("tuple"), storage)).toEqual(original)

    tree.replace("src/data/search/index.ts", "const KIND_EVOLVE = 1\n", "const KIND_EVOLVE = 8\n")
    expect(await load(await buildApp("index"), storage)).toEqual({ ...original, bootstrap: false })

    tree.replace(
      "src/data/search/index.ts",
      'if (sort === "no") return direction',
      'if (sort === "no") return -direction',
    )
    expect(await load(await buildApp("order"), storage)).toEqual({
      ...original,
      bootstrap: false,
      printings: original.printings.toReversed(),
    })
  } finally {
    tree.dispose()
  }
}, 30_000)

it("injects the production identities into the main module and a Worker, and updates dev on dependency edits", async () => {
  const tree = sourceTree()
  const { app } = tree.decoderIds()
  const entry = path.join(tree.root, "probe.ts")
  const imports = 'import { SNAPSHOT_DECODER_ID, SEARCH_DECODER_ID } from "./src/data/decoder-id"'
  tree.write(
    "probe.ts",
    `${imports}\nconsole.log(SNAPSHOT_DECODER_ID, SEARCH_DECODER_ID)\nnew Worker(new URL("./probe-worker.ts", import.meta.url))\n`,
  )
  tree.write(
    "probe-worker.ts",
    `${imports}\nself.postMessage([SNAPSHOT_DECODER_ID, SEARCH_DECODER_ID])\n`,
  )
  const workerLeaf = "src/data/format-v3/decoder-probe.ts"
  tree.write(workerLeaf, "self.postMessage('first version')\n")
  tree.replace(
    "src/data/format-v3/decode-worker.ts",
    'self.addEventListener("message",',
    'void import("./decoder-probe")\nself.addEventListener("message",',
  )
  const server = await createServer({
    root: tree.root,
    configFile: false,
    logLevel: "silent",
    server: { middlewareMode: true, ws: false },
    cacheDir: path.join(tree.root, ".vite"),
    optimizeDeps: { noDiscovery: true },
    plugins: [app, readerSchemaPlugin(tree.schemaFile)],
  })
  const devIds = async () =>
    (await server.transformRequest("/src/data/decoder-id.ts"))?.code.match(/decoder-[a-f0-9]{32}/g)
  try {
    const initial = await devIds()
    expect(initial).toHaveLength(2)
    const production = tree.decoderIds()
    const built = await build({
      root: tree.root,
      configFile: false,
      logLevel: "silent",
      plugins: [production.app],
      worker: { plugins: () => [production.worker()] },
      build: { write: false, rolldownOptions: { input: entry } },
    })
    if ("on" in built) throw new Error("unexpected watch build")
    const files = (Array.isArray(built) ? built : [built]).flatMap(({ output }) => output)
    const main = files.find((file) => file.type === "chunk" && file.isEntry)
    const output = files.find(
      (file) => file.type === "asset" && /^assets\/probe-worker.*\.js$/.test(file.fileName),
    )
    if (output?.type !== "asset" || main?.type !== "chunk")
      throw new Error("missing app or Worker bundle")
    expect(main.code.match(/decoder-[a-f0-9]{32}/g)).toEqual(initial)
    const messages: unknown[] = []
    runInNewContext(String(output.source), {
      self: { postMessage: (message: unknown) => messages.push(message) },
    })
    expect(messages).toEqual([initial])
    tree.write(workerLeaf, "self.postMessage('second version')\n")
    await expect.poll(async () => (await devIds())?.[0]).not.toEqual(initial?.[0])
    expect((await devIds())?.[1]).toBe(initial?.[1])
    const beforeSchemaEdit = await devIds()
    const schema = JSON.parse(readFileSync(tree.schemaFile, "utf8")) as {
      $defs: { DataVersion: { pattern: string } }
    }
    schema.$defs.DataVersion.pattern += "$"
    writeFileSync(tree.schemaFile, JSON.stringify(schema))
    await expect.poll(async () => (await devIds())?.[1]).not.toEqual(beforeSchemaEdit?.[1])
    expect((await devIds())?.[0]).not.toBe(beforeSchemaEdit?.[0])
  } finally {
    await server.close()
    tree.dispose()
  }
}, 30_000)

it("rejects a missing schema, an unresolvable import and an environment read", async () => {
  const tree = sourceTree()
  tree.write("probe.ts", 'export const uiLabel = "Before"\n')
  const buildApp = () =>
    build({
      root: tree.root,
      configFile: false,
      logLevel: "silent",
      plugins: [tree.decoderIds().app],
      build: { write: false, rolldownOptions: { input: path.join(tree.root, "probe.ts") } },
    })
  try {
    tree.replace(
      entries.search,
      "const browserTransport",
      "void import(String(Date.now()))\nconst browserTransport",
    )
    await expect(buildApp()).rejects.toThrow("Declare a resolvable decoder import")
    tree.replace(entries.search, "void import(String(Date.now()))\n", "")
    const decode = "src/data/format-v3/decode.ts"
    tree.replace(decode, "return row", "return import.meta.env.MODE === 'test' ? row : row")
    await expect(buildApp()).rejects.toThrow("Pass environment values into the decoder")
    tree.replace(decode, "return import.meta.env.MODE === 'test' ? row : row", "return row")
    rmSync(tree.schemaFile)
    await expect(buildApp()).rejects.toThrow("contract.schema.json")
  } finally {
    tree.dispose()
  }
})

it.each(["SVE_PRICES_ENABLED", "BUILD_CONFIG.prices"])(
  "rejects the app define %s inside the decoder graph",
  async (key) => {
    const tree = sourceTree()
    try {
      tree.write("probe.ts", 'export const uiLabel = "Before"\n')
      tree.replace("src/data/format-v3/decode.ts", "return row", `return ${key} ? row : {}`)
      const define = { [key]: false }
      await expect(
        build({
          root: tree.root,
          configFile: false,
          logLevel: "silent",
          define,
          plugins: [tree.decoderIds(Object.keys(define)).app],
          build: { write: false, rolldownOptions: { input: path.join(tree.root, "probe.ts") } },
        }),
      ).rejects.toThrow(`App define ${key} is not available to decoder dependencies`)
    } finally {
      tree.dispose()
    }
  },
)

it("keeps both identities stable across checkout paths outside the working directory", async () => {
  const first = sourceTree()
  const moved = sourceTree()
  const identities = async (tree: ReturnType<typeof sourceTree>) => {
    tree.write(
      "probe.ts",
      'import { SNAPSHOT_DECODER_ID, SEARCH_DECODER_ID } from "./src/data/decoder-id"\n' +
        "console.log(SNAPSHOT_DECODER_ID, SEARCH_DECODER_ID)\n",
    )
    const result = await build({
      root: tree.root,
      configFile: false,
      logLevel: "silent",
      plugins: [tree.decoderIds().app],
      build: { write: false, rolldownOptions: { input: path.join(tree.root, "probe.ts") } },
    })
    if ("on" in result) throw new Error("unexpected watch build")
    const files = (Array.isArray(result) ? result : [result]).flatMap(({ output }) => output)
    const main = files.find((file) => file.type === "chunk" && file.isEntry)
    return main?.type === "chunk" ? main.code.match(/decoder-[a-f0-9]{32}/g) : undefined
  }
  try {
    const original = await identities(first)
    expect(original).toHaveLength(2)
    expect(await identities(moved)).toEqual(original)
  } finally {
    first.dispose()
    moved.dispose()
  }
})
