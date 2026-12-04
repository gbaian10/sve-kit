import { execFileSync } from "node:child_process"
import { createHash } from "node:crypto"
import {
  createReadStream,
  existsSync,
  readdirSync,
  readFileSync,
  realpathSync,
  statSync,
} from "node:fs"
import { readFile } from "node:fs/promises"
import type { IncomingMessage, ServerResponse } from "node:http"
import path from "node:path"
import { promisify } from "node:util"
import { brotliCompress, constants as zlib } from "node:zlib"

import { codecovVitePlugin } from "@codecov/vite-plugin"
import { sentryVitePlugin } from "@sentry/vite-plugin"
import tailwindcss from "@tailwindcss/vite"
import basicSsl from "@vitejs/plugin-basic-ssl"
import react from "@vitejs/plugin-react"
import { type Plugin, searchForWorkspaceRoot } from "vite"
import { defineConfig } from "vitest/config"

import { serveLocalPriceFiles } from "./scripts/prices/serve.ts"
import { sentrySampleRate } from "./src/app/sentry-config.ts"

// The reader loads the published contract schema from carddb (one source of truth, no copy).
const contractSchemaDir = path.resolve(
  import.meta.dirname,
  "../carddb/src/sve_carddb/contracts/schema",
)
const contractSchemaFile = path.join(contractSchemaDir, "v3/contract.schema.json")

function readerSchemaPlugin(): Plugin {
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

const MIME: Record<string, string> = { ".json": "application/json", ".webp": "image/webp" }

// Content-addressed files and versioned image URLs never change at the same URL, like on the CDN;
// pointers such as snapshots/preview/current.json must always be refetched.
export function snapshotCacheControl(relative: string, search: string): string {
  const immutable =
    /^snapshots\/(blobs|manifests)\/[0-9a-f]{64}\.json$/.test(relative) ||
    (relative.startsWith("images/") && /^\?v=[1-9][0-9]*$/.test(search))
  return immutable ? "public, max-age=31536000, immutable" : "no-store"
}

export function snapshotEncoding(accept: string | undefined): "br" | undefined {
  // q=0 means the client refuses that encoding.
  const offered = new Set(
    (accept ?? "")
      .split(",")
      .map((token) => token.trim().split(/\s*;\s*/))
      .filter(([, ...params]) => !params.some((param) => /^q=0(\.0{0,3})?$/.test(param)))
      .map(([name]) => name),
  )
  if (offered.has("br")) return "br"
  return undefined
}

// Quality 9 keeps the first dev load quick; the CDN's quality 11 is only slightly smaller.
const compressBrotli = (data: Buffer) =>
  promisify(brotliCompress)(data, { params: { [zlib.BROTLI_PARAM_QUALITY]: 9 } })
// Dev only: the CDN serves precompressed JSON, so compress each file once instead of per request.
const compressed = new Map<string, Promise<Buffer>>()

// Serves a snapshot root (the layout the CDN will have) under a URL prefix during dev/preview.
export function serveSnapshotRoot(prefix: string, dir: string | undefined): Plugin {
  const root = dir === undefined ? undefined : realpathSync(path.resolve(dir))
  const notFound = (res: ServerResponse) => {
    res.statusCode = 404
    res.end()
  }
  const handler = (req: IncomingMessage, res: ServerResponse, next: () => void) => {
    const url = req.url ?? ""
    if (!url.startsWith(`${prefix}/`)) {
      next()
      return
    }
    // An unconfigured root answers 404 like the CDN would, instead of the SPA fallback's HTML.
    if (root === undefined) {
      notFound(res)
      return
    }
    let relative: string
    try {
      relative = decodeURIComponent(url.slice(prefix.length + 1).split("?")[0] ?? "")
    } catch {
      notFound(res)
      return
    }
    if (
      relative.split("/").some((segment) => segment === "" || segment === "." || segment === "..")
    ) {
      notFound(res)
      return
    }
    // Resolve symlinks before the boundary check, so a link inside the root cannot reach outside it.
    let file: string
    try {
      file = realpathSync(path.join(root, relative))
    } catch {
      notFound(res)
      return
    }
    if (!file.startsWith(root + path.sep) || !statSync(file).isFile()) {
      notFound(res)
      return
    }
    const search = url.includes("?") ? url.slice(url.indexOf("?")) : ""
    res.setHeader("Content-Type", MIME[path.extname(file)] ?? "application/octet-stream")
    res.setHeader("Cache-Control", snapshotCacheControl(relative, search))
    const json = path.extname(file) === ".json"
    // Every JSON representation depends on Accept-Encoding, including the uncompressed one.
    if (json) res.setHeader("Vary", "Accept-Encoding")
    const encoding = json ? snapshotEncoding(req.headers["accept-encoding"]) : undefined
    if (encoding === undefined) {
      createReadStream(file).pipe(res)
      return
    }
    const key = `${file}\0${String(statSync(file).mtimeMs)}`
    let body = compressed.get(key)
    if (body === undefined) {
      body = readFile(file).then(compressBrotli)
      compressed.set(key, body)
    }
    body.then(
      (data) => {
        res.setHeader("Content-Encoding", encoding)
        res.setHeader("Content-Length", String(data.length))
        res.end(data)
      },
      () => {
        compressed.delete(key)
        res.statusCode = 500
        res.end()
      },
    )
  }
  return {
    name: `sve-serve-${prefix.slice(1)}`,
    configureServer(server) {
      server.middlewares.use(handler)
    },
    configurePreviewServer(server) {
      server.middlewares.use(handler)
    },
  }
}

export const FIXTURE_ROOT = path.join(import.meta.dirname, "fixtures/snapshot")
// The WebGPU binary exceeds Workers' 25 MiB asset limit. Pin both CDN binaries to the installed
// JavaScript package so a dependency update cannot silently pair it with an incompatible binary.
const ORT_DIST = path.join(import.meta.dirname, "node_modules/onnxruntime-web/dist")
function scanRuntimePins(): string {
  const version = (
    JSON.parse(
      readFileSync(
        path.join(import.meta.dirname, "node_modules/onnxruntime-web/package.json"),
        "utf8",
      ),
    ) as { version: string }
  ).version
  // Each entry names the one binary its own glue code was built for (the WebGPU entry has moved
  // between builds), so the pin is read from the entry the scanner imports, not written by hand.
  const pin = (entry: string) => {
    const files = new Set(
      readFileSync(path.join(ORT_DIST, entry), "utf8").match(/ort-wasm-simd-threaded[\w.]*\.wasm/g),
    )
    const [file] = files
    if (files.size !== 1 || file === undefined)
      throw new Error(`${entry} must name exactly one binary, found ${[...files].join(", ")}`)
    const bytes = readFileSync(path.join(ORT_DIST, file))
    return { file, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") }
  }
  return JSON.stringify({
    version,
    cpu: pin("ort.wasm.bundle.min.mjs"),
    webgpu: pin("ort.webgpu.bundle.min.mjs"),
  })
}

// Local snapshot roots: SVE_EXPORT_DIR (else the committed fixture) at /cdn, SVE_PREVIEW_DIR at /cdn-preview.
export function snapshotRoots(environment: NodeJS.ProcessEnv): { cdn: string; preview?: string } {
  const root = (name: string): string | undefined => {
    const value = environment[name]
    if (value === undefined || value === "") return undefined
    if (!path.isAbsolute(value)) {
      throw new Error(`${name} must be an absolute path when set`)
    }
    return value
  }
  const preview = root("SVE_PREVIEW_DIR")
  return {
    cdn: root("SVE_EXPORT_DIR") ?? FIXTURE_ROOT,
    ...(preview === undefined ? {} : { preview }),
  }
}

export interface SiteBuild {
  /** `local` for a build nobody deployed (the dev server, CI); `dev` and `prod` name the site. */
  readonly deploy: "local" | "dev" | "prod"
  /** `YY.M.D` for a production release; empty everywhere else. */
  readonly version: string
  readonly commit: string
}

// docs/operations/releases.md: production builds carry the release's YY.M.D (Asia/Taipei, no
// zero padding); the development site is identified by its commit alone.
const SITE_VERSION = /^(\d{2})\.([1-9]|1[0-2])\.([1-9]|[12]\d|3[01])$/
const COMMIT = /^[0-9a-f]{40}$/

function isReleaseDate(version: string): boolean {
  const parts = SITE_VERSION.exec(version)
  if (!parts) return false
  const [, year, month, day] = parts
  const lastDay = new Date(Date.UTC(2000 + Number(year), Number(month), 0)).getUTCDate()
  return Number(day) <= lastDay
}

export function siteBuild(environment: NodeJS.ProcessEnv): SiteBuild {
  const deploy = environment["SVE_SITE_DEPLOY"] || "local"
  if (deploy !== "local" && deploy !== "dev" && deploy !== "prod")
    throw new Error(`SVE_SITE_DEPLOY must be local, dev or prod, got ${deploy}`)
  const version = environment["SVE_SITE_VERSION"] ?? ""
  if (deploy === "prod" && !isReleaseDate(version))
    throw new Error(`SVE_SITE_VERSION must be YY.M.D for a prod build, got ${version || "nothing"}`)
  if (deploy !== "prod" && version !== "")
    throw new Error("SVE_SITE_VERSION is only for prod builds; other builds show their commit")
  const commit = (
    environment["SVE_SITE_COMMIT"] ||
    execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" })
  ).trim()
  if (!COMMIT.test(commit)) throw new Error(`site commit must be a full SHA-1, got ${commit}`)
  return { deploy, version, commit }
}

// Tests never ship, so editing one must not discard results cached by the browser.
const isTestFile = (file: string) =>
  /\.test\.[cm]?[jt]sx?$/.test(file) ||
  file.split(path.sep).includes("test-utils") ||
  path.basename(file) === "test-setup.ts"

/** Content hash of every non-test file under the given files and directories; missing ones are skipped. */
export function buildIdentity(inputs: readonly string[], base: string): string {
  const files = inputs.flatMap((input) => {
    if (!existsSync(input)) return []
    if (!statSync(input).isDirectory()) return [input]
    return readdirSync(input, { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => path.join(entry.parentPath, entry.name))
  })
  const hash = createHash("sha256")
  for (const file of files.filter((file) => !isTestFile(file)).sort()) {
    hash.update(path.relative(base, file)).update("\0").update(readFileSync(file)).update("\0")
  }
  return hash.digest("hex").slice(0, 16)
}

const BUILD_ID_MODULE = path.join(import.meta.dirname, "src/data/build-id.ts")
const BUILD_INPUTS = [
  path.join(import.meta.dirname, "src"),
  contractSchemaDir,
  ...[
    "bun.lock",
    "package.json",
    "vite.config.ts",
    "tsconfig.json",
    "tsconfig.base.json",
    "tsconfig.app.json",
    "tsconfig.node.json",
  ].map((file) => path.join(import.meta.dirname, file)),
]

// Cached decoded snapshots are valid only for the code that verified them. A define would be fixed
// for the whole dev session, so dev recomputes the hash on each edit and reloads this one module.
function buildIdPlugin(inputs: readonly string[]): Plugin {
  const compute = () => buildIdentity(inputs, import.meta.dirname)
  let id = compute()
  const tracked = (file: string) =>
    !isTestFile(file) && inputs.some((input) => file === input || file.startsWith(input + path.sep))
  return {
    name: "sve-build-id",
    enforce: "pre",
    transform(code, moduleId) {
      const [file, query = ""] = moduleId.split("?")
      // `?raw` and `?url` imports read the file itself (the i18n usage test does); only the module
      // that runs gets the value. HMR's `?t=` reloads still need it.
      if (file !== BUILD_ID_MODULE || /(?:^|&)(?:raw|url)(?:[=&]|$)/.test(query)) return undefined
      return { code: code.replace("= __SVE_BUILD_ID__", `= ${JSON.stringify(id)}`), map: null }
    },
    configureServer(server) {
      server.watcher.add([...inputs])
      server.watcher.on("all", (_event, file) => {
        if (!tracked(file)) return
        id = compute()
        for (const environment of Object.values(server.environments))
          for (const stale of environment.moduleGraph.getModulesByFile(BUILD_ID_MODULE) ?? [])
            environment.moduleGraph.invalidateModule(stale)
      })
    },
  }
}

const THEME_BOOT_TAG = '<script src="/theme-boot.js"></script>'

// The theme script blocks the first paint, and a fixed file name is revalidated on every load; inline
// it so a reload does not wait one round trip for it. public/theme-boot.js stays the tested source.
export function inlineThemeBoot(): Plugin {
  return {
    name: "sve-inline-theme-boot",
    transformIndexHtml(html) {
      if (!html.includes(THEME_BOOT_TAG))
        throw new Error("index.html no longer loads theme-boot.js")
      const source = readFileSync(path.join(import.meta.dirname, "public/theme-boot.js"), "utf8")
      return html.replace(THEME_BOOT_TAG, () => `<script>${source}</script>`)
    },
  }
}

const { cdn: cdnDir, preview: previewDir } = snapshotRoots(process.env)
const site = siteBuild(process.env)
const devHttps = process.env["SVE_DEV_HTTPS"] === "1"
const tlsCertPath = process.env["SVE_DEV_TLS_CERT"]
const tlsKeyPath = process.env["SVE_DEV_TLS_KEY"]
const codecovToken = process.env["CODECOV_TOKEN"]
// A local `wrangler dev` of the Worker (docs/deployment/cloudflare-development.md §12) answers /api/.
const devWorker = process.env["SVE_DEV_WORKER"]
let tlsCertificate: { cert: Buffer; key: Buffer } | undefined

if (devHttps && (tlsCertPath !== undefined || tlsKeyPath !== undefined)) {
  if (tlsCertPath === undefined || tlsKeyPath === undefined) {
    throw new Error("SVE_DEV_TLS_CERT and SVE_DEV_TLS_KEY must be set together")
  }
  if (!path.isAbsolute(tlsCertPath) || !path.isAbsolute(tlsKeyPath)) {
    throw new Error("SVE_DEV_TLS_CERT and SVE_DEV_TLS_KEY must be absolute paths")
  }
  try {
    tlsCertificate = {
      cert: readFileSync(tlsCertPath),
      key: readFileSync(tlsKeyPath),
    }
  } catch (cause) {
    throw new Error("Unable to read SVE_DEV_TLS_CERT or SVE_DEV_TLS_KEY", { cause })
  }
}

// onnxruntime-web addresses its binaries with `new URL(…, import.meta.url)`, which Vite would bundle
// as assets. The scanner always passes the binary it downloaded, so those URLs are never fetched.
function ortBinariesNotBundled(): Plugin {
  return {
    name: "sve-ort-binaries-not-bundled",
    enforce: "pre",
    transform(code, id) {
      if (!id.includes("onnxruntime-web")) return null
      const out = code.replace(
        /new URL\(("ort-wasm-[^"]+\.wasm"),\s*import\.meta\.url\)/g,
        'new URL($1, "https://invalid.invalid/")',
      )
      return out === code ? null : { code: out, map: null }
    },
  }
}

// Tailwind scans source independently of JavaScript tree-shaking.
function excludePriceUtilities(): Plugin {
  return {
    name: "sve-exclude-price-utilities",
    enforce: "pre",
    transform(code, id) {
      if (id !== path.join(import.meta.dirname, "src/styles/index.css")) return
      return code + '\n@source not "../prices";\n'
    },
  }
}

function omitDevSourceFromProdMaps(): Plugin {
  return {
    name: "sve-omit-dev-source-from-prod-maps",
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        for (const chunk of Object.values(bundle)) {
          if (chunk.type !== "chunk" || !chunk.map?.sourcesContent) continue
          const map = chunk.map
          // The shared pages contain compile-time feature guards even when the output drops them.
          // Keep their mappings and all other source content for Sentry.
          map.sourcesContent = map.sourcesContent.map((source) =>
            /SVE_PRICES_ENABLED/.test(source) ? "" : source,
          )
          const asset = bundle[chunk.fileName + ".map"]
          if (asset?.type === "asset") asset.source = map.toString()
        }
      },
    },
  }
}

const config = defineConfig({
  build: { sourcemap: "hidden", license: { fileName: "third-party-licenses.md" } },
  // Only these values reach browser code: dev starts on the preview root when a preview is
  // configured and /cdn is still the fixture (src/app/dev-root.ts); the scanner pins the ONNX
  // Runtime binaries it downloads (src/data/scan-runtime.ts); settings show the site build.
  define: {
    "import.meta.env.SVE_PREVIEW_CONFIGURED": JSON.stringify(previewDir === undefined ? "" : "1"),
    "import.meta.env.SVE_CDN_IS_FIXTURE": JSON.stringify(cdnDir === FIXTURE_ROOT ? "1" : ""),
    "import.meta.env.SVE_SCAN_RUNTIME_PINS": JSON.stringify(scanRuntimePins()),
    SVE_PRICES_ENABLED: site.deploy !== "prod",
    "import.meta.env.SVE_SITE_DEPLOY": JSON.stringify(site.deploy),
    "import.meta.env.SVE_SITE_VERSION": JSON.stringify(site.version),
    "import.meta.env.SVE_SITE_COMMIT": JSON.stringify(site.commit),
    "import.meta.env.SVE_SENTRY_SAMPLE_RATE": JSON.stringify(
      sentrySampleRate(site.deploy, process.env["SVE_SENTRY_PROD_SAMPLE_RATE"]),
    ),
  },
  plugins: [
    buildIdPlugin(BUILD_INPUTS),
    readerSchemaPlugin(),
    inlineThemeBoot(),
    ortBinariesNotBundled(),
    // LAN requests need a secure context for snapshot verification and offline caching.
    ...(devHttps && tlsCertificate === undefined ? [basicSsl()] : []),
    react(),
    ...(site.deploy === "prod" ? [excludePriceUtilities(), omitDevSourceFromProdMaps()] : []),
    tailwindcss(),
    serveSnapshotRoot("/cdn", cdnDir),
    serveSnapshotRoot("/cdn-preview", previewDir),
    ...(site.deploy === "prod" ? [] : [serveLocalPriceFiles(process.env["SVE_PRICES_LOCAL_DIR"])]),
    // Only the CI build has a token, so local builds and deploys never write the stats file into dist/.
    // The plugin declares Vite 4-6 only; re-check it after a Vite or plugin upgrade.
    ...(codecovToken
      ? [
          codecovVitePlugin({
            enableBundleAnalysis: true,
            bundleName: "sve-web",
            uploadToken: codecovToken,
            telemetry: false,
          }),
        ]
      : []),
  ],
  server: {
    ...(tlsCertificate === undefined ? {} : { https: tlsCertificate }),
    ...(devWorker === undefined
      ? {}
      : { proxy: { "/api/": { target: devWorker, changeOrigin: true } } }),
    fs: {
      allow: [
        searchForWorkspaceRoot(process.cwd()),
        contractSchemaDir,
        path.resolve(import.meta.dirname, "../tests/fixtures"),
      ],
    },
  },
  preview: {
    ...(tlsCertificate === undefined ? {} : { https: tlsCertificate }),
  },
  worker: {
    plugins: () => [buildIdPlugin(BUILD_INPUTS), readerSchemaPlugin()],
    rolldownOptions: {
      output: {
        entryFileNames: (chunk) =>
          chunk.name === "image-sw" ? "image-sw.js" : "assets/[name]-[hash].js",
      },
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./tests/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}", "tests/**/*.test.ts", "scripts/**/*.test.ts"],
    // v8 coverage makes the UI tests about 1.7x slower; several CardsPage cases sit near the 5 s default.
    testTimeout: 15_000,
    // Off by default so local runs stay fast; CI passes --coverage. Branch coverage was 86.3% when
    // this gate was added: raise the threshold as tests grow.
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      // The generated contract holds types only; its validator is plain JavaScript, outside `include`.
      exclude: [
        "**/*.test.*",
        "**/*.d.ts",
        "src/battle/contract/generated/**",
        "src/battle/engine/generated/**",
      ],
      reporter: ["lcovonly", "json-summary", "text-summary"],
      thresholds: { branches: 85 },
    },
  },
})

export default defineConfig(({ command }) => {
  if (command !== "build") return config
  const token = site.deploy === "local" ? undefined : process.env["SENTRY_AUTH_TOKEN"]
  const upload: Plugin = {
    name: "sve-sentry-sourcemaps-notice",
    buildStart() {
      process.stdout.write("Sentry: skipping browser source map upload for this build.\n")
    },
  }
  return {
    ...config,
    plugins: [
      ...(config.plugins ?? []),
      token
        ? sentryVitePlugin({
            authToken: token,
            org: "svekit",
            project: "svekit-web",
            telemetry: false,
            release: { name: site.commit, inject: false, setCommits: false },
          })
        : upload,
    ],
  }
})
