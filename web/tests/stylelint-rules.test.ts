// @vitest-environment node
import path from "node:path"

import stylelint from "stylelint"
import { describe, expect, it } from "vitest"

const root = path.resolve(import.meta.dirname, "..")

async function rulesFor(code: string, file = "src/styles/app.css"): Promise<string[]> {
  const { results } = await stylelint.lint({
    code,
    codeFilename: path.join(root, file),
    configFile: path.join(root, "stylelint.config.js"),
  })
  return (results[0]?.warnings ?? []).map((warning) => warning.rule).sort()
}

describe("stylelint rules", () => {
  it("rejects named colours, 100vh and !important", async () => {
    expect(await rulesFor(".a { color: red !important; height: 100vh; }")).toEqual([
      "color-named",
      "declaration-no-important",
      "unit-disallowed-list",
    ])
  })

  it("accepts the Tailwind theme reset of colour tokens", async () => {
    const code = "@theme inline { --color-*: initial; --color-text: var(--text); }"
    expect(await rulesFor(code)).toEqual([])
  })

  it("allows colour literals only in the token file", async () => {
    const code = ":root {\n  --text: oklch(24% 0.01 250deg);\n  --edge: #000;\n}"
    expect(await rulesFor(code, "src/styles/tokens.css")).toEqual([])
    expect(await rulesFor(code)).toEqual(["color-no-hex", "function-disallowed-list"])
  })
})
