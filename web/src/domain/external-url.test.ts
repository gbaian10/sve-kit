import { expect, it } from "vitest"

import { externalHttpsUrl } from "./external-url"

it("keeps absolute HTTPS links, including fragments", () => {
  const url = "https://example.test/rules.pdf?edition=en#page=2"
  expect(externalHttpsUrl(url)).toBe(url)
})

it.each([
  "http://example.test",
  "//example.test",
  "javascript:void(0)",
  "https:/example.test",
  "https://example.test:bad/",
  "https://user@example.test/",
  "https://example.test\\page",
  "https://example.test/\npage",
])("rejects a non-HTTPS or malformed external link (%s)", (url) => {
  expect(externalHttpsUrl(url)).toBeUndefined()
})
