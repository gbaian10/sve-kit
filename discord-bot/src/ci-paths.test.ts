import { execFileSync } from "node:child_process"
import { readFileSync } from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import ts from "typescript"
import { describe, expect, it } from "vitest"

import { EMOJI_FILES } from "./discord/emoji-sync"

// The bot is built from web's modules by path, so a change there can break it. CI and the
// pre-push hooks run the bot's checks for the web paths they list; this keeps the lists whole.

const REPO = fileURLToPath(new URL("../..", import.meta.url))
const read = (file: string) => readFileSync(path.join(REPO, file), "utf8")

// Vitest runs on Node. Use the same Bun installation that runs the bot's checks to parse YAML.
function yaml<T>(source: string): T {
  return JSON.parse(
    execFileSync("bun", ["-p", "JSON.stringify(Bun.YAML.parse(await Bun.stdin.text()))"], {
      input: source,
      encoding: "utf8",
    }),
  ) as T
}

interface WorkflowStep {
  id?: string
  with?: { filters?: string }
}

function ciPaths(): string[] {
  const workflow = yaml<{ jobs: { changes: { steps: WorkflowStep[] } } }>(
    read(".github/workflows/ci.yml"),
  )
  const filters = workflow.jobs.changes.steps.find((step) => step.id === "filter")?.with?.filters
  if (!filters) throw new Error("missing workflow path filters")
  return yaml<{ discord_bot: string[] }>(filters).discord_bot
}

interface Hook {
  id: string
  files?: string
  stages?: string[]
}

function hookPaths(id: string): string {
  const config = yaml<{ repos: { hooks: Hook[] }[] }>(read(".pre-commit-config.yaml"))
  const hook = config.repos.flatMap((repo) => repo.hooks).find((entry) => entry.id === id)
  if (!hook?.files || !hook.stages?.includes("pre-push"))
    throw new Error(`missing pre-push filter for ${id}`)
  return hook.files
}

function reached(): string[] {
  const bot = path.join(REPO, "discord-bot")
  const config = ts.getParsedCommandLineOfConfigFile(path.join(bot, "tsconfig.json"), undefined, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic: (diagnostic) => {
      throw new Error(ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"))
    },
  })
  if (!config) throw new Error("the bot's tsconfig could not be read")
  const program = ts.createProgram({ rootNames: config.fileNames, options: config.options })
  const imported = program
    .getSourceFiles()
    .map((file) => path.relative(REPO, file.fileName))
    .filter((file) => !file.startsWith("..") && !file.split(path.sep).includes("node_modules"))
  return [
    ...imported,
    ...[...EMOJI_FILES.values()].map((file) => `web/src/assets/${file}`),
    // Read by tests: the synthetic snapshot, and the site's colours the bot's are checked against.
    "web/fixtures/snapshot/snapshots/versions/index.json",
    "web/src/styles/tokens.css",
    // What the type check and the install depend on.
    "web/tsconfig.base.json",
    "web/package.json",
    "web/bun.lock",
    "mise.toml",
    ".github/workflows/ci.yml",
    ".pre-commit-config.yaml",
  ]
}

describe("the paths that run the bot's checks", () => {
  const included = reached()
  const excluded = ["web/src/app/routes.tsx", "web/src/prices/CardPrices.tsx", "web/vite.config.ts"]

  it("selects the bot's transitive inputs in CI", () => {
    const globs = ciPaths()
    const selected = (file: string) => globs.some((glob) => path.matchesGlob(file, glob))
    expect(included).toContain("carddb/src/sve_carddb/contracts/schema/v3/contract.schema.json")
    expect(included.filter((file) => !selected(file))).toEqual([])
    expect(excluded.filter(selected)).toEqual([])
  })

  it.each(["discord-bot-typecheck", "discord-bot-test"])("selects the same inputs for %s", (id) => {
    // Hook file patterns use Python's verbose regular expressions.
    const mismatches = execFileSync(
      "python3",
      [
        "-c",
        [
          "import json, re, sys",
          "pattern, included, excluded = json.load(sys.stdin)",
          "matches = re.compile(pattern).search",
          "print(json.dumps([f for f in included if not matches(f)] + [f for f in excluded if matches(f)]))",
        ].join("\n"),
      ],
      { encoding: "utf8", input: JSON.stringify([hookPaths(id), included, excluded]) },
    )
    expect(JSON.parse(mismatches)).toEqual([])
  })
})
