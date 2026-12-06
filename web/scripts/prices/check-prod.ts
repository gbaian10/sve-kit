import assert from "node:assert/strict"
import { readdir, readFile } from "node:fs/promises"
import path from "node:path"

import { chromium } from "playwright"
import { preview } from "vite"

const dist = path.resolve(import.meta.dirname, "../../dist")
const files = await readdir(dist, { recursive: true, withFileTypes: true })
const absent = [
  /\/prices-private\//,
  /sve-price\/(?:index|latest|history|shops)@1/,
  /(?:index|src)[/\\](?:data[/\\])?prices[/\\]/,
  /\b(?:CardPrices|PriceSettings|PriceChart|priceSlot|usePriceIndex|SVE_PRICES_ENABLED)\b/,
  /PRICE_PRIVATE_BUCKET|cardPrices|Prices are temporarily unavailable|sve-prices-test-only/,
  /\b(?:DeckPricesPage|DeckPriceLink|deckPrices|bg-condition-)\b|Price this deck/,
]

for (const entry of files) {
  const relative = path.relative(dist, path.join(entry.parentPath, entry.name))
  assert.doesNotMatch(
    relative,
    /(?:^|[/\\])(?:CardPrices|PriceSettings|PriceChart|prices(?:-private)?)[-./\\]/i,
  )
  if (!entry.isFile()) continue
  const content = await readFile(path.join(dist, relative), "utf8")
  for (const pattern of absent)
    assert.doesNotMatch(content, pattern, "Price content in " + relative)
}

const server = await preview({ preview: { host: "127.0.0.1", port: 0 } })
try {
  const address = server.httpServer.address()
  assert.ok(address && typeof address !== "string")
  const origin = "http://127.0.0.1:" + String(address.port)
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ locale: "en" })
    const priceRequests: string[] = []
    page.on("request", (request) => {
      if (new URL(request.url()).pathname.startsWith("/prices-private"))
        priceRequests.push(request.url())
    })
    await page.route("**/*", (route) =>
      new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
    )
    await page.goto(origin + "/cards/BP01-001")
    await page.locator("article h1").getByText("BP01-001", { exact: true }).waitFor()
    await page.locator("article section h2").first().waitFor()
    await page.evaluate("window.scrollTo(0, document.body.scrollHeight)")
    await page.waitForLoadState("networkidle")
    assert.equal(await page.getByText("Card prices", { exact: true }).count(), 0)

    await page.goto(origin + "/settings")
    await page
      .getByRole("heading", { level: 1, name: "Account and settings", exact: true })
      .waitFor()
    await page.evaluate("window.scrollTo(0, document.body.scrollHeight)")
    await page.waitForLoadState("networkidle")
    assert.equal(await page.getByText("Card prices", { exact: true }).count(), 0)

    // The deck price page is not routed in production.
    await page.goto(origin + "/decks/prices?d=SVEK-AgAAAAA")
    await page.waitForLoadState("networkidle")
    assert.equal(await page.getByText("Deck prices", { exact: true }).count(), 0)
    assert.deepEqual(priceRequests, [])
  } finally {
    await browser.close()
  }
} finally {
  await server.close()
}
process.stdout.write("Production artifacts and the page request logs are free of price content.\n")
