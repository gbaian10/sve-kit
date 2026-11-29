import { expect, it } from "vitest"

import { loadComprehensiveRules } from "./load"
import { RULES_VERSIONS } from "./versions"

it("names the same edition versions the rules page loads", async () => {
  const [jp, en] = await Promise.all([loadComprehensiveRules("jp"), loadComprehensiveRules("en")])
  expect(RULES_VERSIONS).toEqual({ jp: jp.index.version, en: en.index.version })
})
