import { fileURLToPath } from "node:url"

import { expect, it } from "bun:test"

const bot = fileURLToPath(new URL("..", import.meta.url))
const source = `
import { Database } from "bun:sqlite"
export const database = Database
export const load = () => import("bun:sqlite")
export const loadWithRequire = () => require("bun:sqlite")
export const file = Bun.file("sample.txt")
export const globalFile = globalThis.Bun.file("sample.txt")
`

const NODE_RUNTIME_RULES = new Set([
  "@typescript-eslint/no-restricted-imports",
  "no-restricted-globals",
  "no-restricted-syntax",
])

function diagnostics(filename: string) {
  const result = Bun.spawnSync(
    [process.execPath, "run", "lint", "--stdin", "--stdin-filename", filename, "--format=json"],
    { cwd: bot, stdin: Buffer.from(source) },
  )
  const output = JSON.parse(result.stdout.toString()) as { messages: { ruleId: string }[] }[]
  return {
    status: result.exitCode,
    rules: output
      .flatMap(({ messages }) => messages.map(({ ruleId }) => ruleId))
      .filter((rule) => NODE_RUNTIME_RULES.has(rule))
      .sort(),
  }
}

it("rejects Bun APIs in source that must remain compatible with Node.js", () => {
  expect(diagnostics("src/node-runtime-sample.ts")).toEqual({
    status: 1,
    rules: [
      "@typescript-eslint/no-restricted-imports",
      "no-restricted-globals",
      "no-restricted-globals",
      "no-restricted-syntax",
      "no-restricted-syntax",
    ],
  })
})

it("allows Bun APIs in test files", () => {
  expect(diagnostics("src/node-runtime-sample.test.ts").rules).toEqual([])
})
