import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import { readFile } from "node:fs/promises"
import path from "node:path"

import { build, normalizePath, parseSync, type Plugin, Visitor } from "vite"

export function readerSchemaPlugin(contractSchemaFile: string): Plugin {
  return {
    name: "sve-reader-schema",
    enforce: "pre",
    load(id) {
      if (id !== contractSchemaFile) return
      const schema = JSON.parse(readFileSync(id, "utf8")) as {
        $defs: Record<string, Record<string, unknown>>
      }
      const definitions = Object.fromEntries(
        Object.entries(schema.$defs).map(([name, definition]) => [
          name,
          {
            "x-columns": definition["x-columns"],
            "x-types": definition["x-types"],
            "x-primary-key": definition["x-primary-key"],
            "x-fragments": definition["x-fragments"],
            properties: name === "Manifest" ? definition["properties"] : undefined,
            pattern: name === "DataVersion" ? definition["pattern"] : undefined,
          },
        ]),
      )
      return JSON.stringify({ $defs: definitions })
    },
  }
}

const identityModule = "src/data/decoder-id.ts"

interface DecoderIdentityOptions {
  readonly root: string
  readonly entries: { snapshot: string; search: string }
  readonly inputs: readonly string[]
  readonly schemaFile: string
}

// Run Vite's browser build on the cache entry points. Its output includes the projected reader
// schema, resolved dynamic chunks and the separate bundles it found through Worker URLs.
async function decoderIdentity(
  options: DecoderIdentityOptions,
  entry: string,
  inputs: readonly (readonly [string, Buffer])[],
  track: (file: string) => void,
): Promise<string> {
  const modules = new Set<string>()
  const relative = (id: string) =>
    path.isAbsolute(id) ? normalizePath(path.relative(options.root, id)) : id
  const inspect = (): Plugin => ({
    name: "sve-decoder-graph",
    moduleParsed({ id, code, importedIds, dynamicallyImportedIds }) {
      if (path.isAbsolute(id)) track(id.split("?")[0] ?? id)
      modules.add(
        JSON.stringify([
          relative(id),
          importedIds.map(relative),
          dynamicallyImportedIds.map(relative),
        ]),
      )
      if (id.startsWith("\0__vite-browser-external"))
        this.error(`Decoder dependency must be bundled: ${id}`)
      if (code === null) return
      new Visitor({
        ImportExpression: (node) => {
          if (node.source.type !== "Literal" || typeof node.source.value !== "string")
            this.error(`Declare a resolvable decoder import in ${id}`)
        },
        // This build loads no .env files or app defines, so their values would not reach the hash.
        MemberExpression: (node) => {
          if (
            node.object.type === "MetaProperty" &&
            node.property.type === "Identifier" &&
            node.property.name === "env"
          )
            this.error(`Pass environment values into the decoder instead of reading them in ${id}`)
        },
        NewExpression: (node) => {
          if (
            node.callee.type !== "Identifier" ||
            (node.callee.name !== "Worker" && node.callee.name !== "SharedWorker")
          )
            return
          const [url] = node.arguments
          const reference = url?.type === "NewExpression" ? url.arguments[0] : undefined
          // A resolved Worker has a Vite-generated bundle reference at this stage.
          if (
            reference?.type !== "MemberExpression" ||
            reference.object.type !== "MetaProperty" ||
            reference.property.type !== "Identifier" ||
            !reference.property.name.startsWith("ROLLDOWN_FILE_URL_")
          )
            this.error(`Declare a resolvable decoder Worker URL in ${id}`)
        },
      }).visit(parseSync(id, code, { lang: "js" }).program)
    },
    generateBundle(_output, bundle) {
      for (const file of Object.values(bundle)) {
        if (file.type === "asset") {
          for (const source of file.originalFileNames) track(path.resolve(options.root, source))
          continue
        }
        for (const dependency of [...file.imports, ...file.dynamicImports])
          if (!Object.hasOwn(bundle, dependency))
            this.error(`Decoder dependency must be bundled: ${dependency}`)
      }
    },
  })
  const result = await build({
    root: options.root,
    configFile: false,
    envDir: false,
    publicDir: false,
    logLevel: "silent",
    plugins: [readerSchemaPlugin(options.schemaFile), inspect()],
    worker: { format: "es", plugins: () => [readerSchemaPlugin(options.schemaFile), inspect()] },
    build: {
      write: false,
      minify: false,
      modulePreload: false,
      rolldownOptions: { input: path.join(options.root, entry), treeshake: false },
    },
  })
  if ("on" in result) throw new Error("Unexpected decoder watch build")
  const hash = createHash("sha256")
  for (const [file, bytes] of inputs) hash.update(file).update("\0").update(bytes).update("\0")
  for (const module of [...modules].sort()) hash.update(module).update("\0")
  const bundles = (Array.isArray(result) ? result : [result]).flatMap(({ output }) => output)
  for (const file of bundles.sort((a, b) => a.fileName.localeCompare(b.fileName, "en")))
    hash
      .update(file.fileName)
      .update("\0")
      .update(file.type === "chunk" ? file.code : file.source)
      .update("\0")
  return `decoder-${hash.digest("hex").slice(0, 32)}`
}

export function decoderIdentityPlugins(options: DecoderIdentityOptions) {
  const modulePath = normalizePath(path.join(options.root, identityModule))
  const tracked = new Set([
    normalizePath(options.schemaFile),
    ...options.inputs.map((file) => normalizePath(path.join(options.root, file))),
  ])
  let identities: Promise<readonly [string, string]> | undefined
  let watch: ((file: string) => void) | undefined
  const track = (file: string) => {
    file = normalizePath(file)
    if (tracked.has(file)) return
    tracked.add(file)
    watch?.(file)
  }
  const compute = async () => {
    const inputs = await Promise.all(
      options.inputs.map(
        async (file) => [file, await readFile(path.join(options.root, file))] as const,
      ),
    )
    return Promise.all([
      decoderIdentity(options, options.entries.snapshot, inputs, track),
      decoderIdentity(options, options.entries.search, inputs, track),
    ])
  }
  const inject = (): Plugin => ({
    name: "sve-decoder-identity",
    enforce: "pre",
    async transform(code, id) {
      const [file, query = ""] = id.split("?")
      if (file !== modulePath || /(?:^|&)(?:raw|url)(?:[=&]|$)/.test(query)) return
      const [snapshot, search] = await (identities ??= compute())
      return {
        code: code
          .replace("= __SVE_SNAPSHOT_DECODER_ID__", `= ${JSON.stringify(snapshot)}`)
          .replace("= __SVE_SEARCH_DECODER_ID__", `= ${JSON.stringify(search)}`),
        map: null,
      }
    },
  })
  const app: Plugin = {
    ...inject(),
    async buildStart() {
      if (this.environment.config.command === "build") await (identities = compute())
    },
    configureServer(server) {
      watch = (file) => {
        server.watcher.add(file)
      }
      server.watcher.add([...tracked])
      server.watcher.on("all", (_event, file) => {
        const source = normalizePath(file)
        if (
          !tracked.has(source) &&
          !(_event === "add" && source.startsWith(`${options.root}/src/`))
        )
          return
        identities = undefined
        for (const environment of Object.values(server.environments))
          for (const module of environment.moduleGraph.getModulesByFile(modulePath) ?? [])
            environment.moduleGraph.invalidateModule(module)
        // HMR cannot replace a decoder in a Worker that the old page has already started.
        server.ws.send({ type: "full-reload" })
      })
    },
  }
  return { app, worker: inject }
}
