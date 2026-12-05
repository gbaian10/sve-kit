import { existsSync } from "node:fs"
import path from "node:path"
import { parseArgs } from "node:util"

import { diskCachedFetcher, directoryFetcher } from "./data/fetcher"
import { loadCardData } from "./data/load"
import { decodeCustomId, decodeListId, IMAGE_SIZES } from "./reply/custom-id"
import type { EmojiTable } from "./reply/emoji"
import { replyLayout } from "./price/preview"
import { replyToPriceControl, replyToPriceQuery } from "./price/respond"
import { samplePrices } from "./price/sample"
import { repliesToMessage, replyToListControl, replyToQuery, replyToState } from "./respond"

// Command-line trial: prints the replies the bot would send, without connecting to Discord.
//   bun run try -- --root <export root> "what does [[BP04-124]] do"
//   bun run try -- --root <export root> --query 公主
//   bun run try -- --root <export root> --control v3:lang:l:60593:ja:0:60593:zh:0
//   bun run try -- --root <export root> --price --query BP04-124
// --price draws the price preview, with made-up quotes: the real ones are private.
// --image small draws the card image of a query beside the name, as its button would;
// --bare leaves the controls out.
// Add --emoji to see where icons go: every emoji is written as `<:name:0>`, as if uploaded.

// Bun has a global Worker, and the bundled decoder would look for a worker file that the single
// output file does not contain; without the global it decodes on this thread, as on Node.
if ("Bun" in globalThis) Reflect.set(globalThis, "Worker", undefined)

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    root: { type: "string" },
    entry: { type: "string", default: "preview" },
    cache: { type: "string" },
    site: { type: "string" },
    query: { type: "string" },
    control: { type: "string" },
    price: { type: "boolean", default: false },
    select: { type: "string" },
    emoji: { type: "boolean", default: false },
    image: { type: "string" },
    bare: { type: "boolean", default: false },
  },
})
if (
  values.root === undefined ||
  (values.entry !== "preview" && values.entry !== "index") ||
  (values.price &&
    ((values.query === undefined) === (values.control === undefined) ||
      (values.select !== undefined && values.control === undefined))) ||
  (!values.price && values.select !== undefined)
) {
  console.error(
    "usage: cli --root <export root> [--entry preview|index] [--cache <dir>] [--site <origin>] [--emoji]\n" +
      `           [--image ${IMAGE_SIZES.join("|")}] [--bare]\n` +
      '           (--query <text> | --control <custom_id> | "<message with [[…]]>")\n' +
      "           --price (--query <text> | --control <custom_id> [--select <int_id>])",
  )
  process.exit(2)
}
const root = path.resolve(values.root)
const base = "https://export.invalid/root"
const local = directoryFetcher(base, root)
const started = performance.now()
const data = await loadCardData(base, {
  fetch: values.cache === undefined ? local : diskCachedFetcher(local, path.resolve(values.cache)),
  entry: values.entry,
})
console.error(
  `loaded ${data.dataVersion}: ${String(data.records.list.length)} cards in ${(performance.now() - started).toFixed(0)} ms`,
)
// Stands in for the uploaded emojis: any base name asked for gets a placeholder reference.
const placeholders: EmojiTable = {
  get: (base) => (base === "" ? undefined : `<:${base}:0>`),
}
const imageSize = IMAGE_SIZES.find((size) => size === values.image)
const options = {
  ...(values.site !== undefined ? { siteUrl: values.site } : {}),
  ...(values.emoji ? { emoji: placeholders } : {}),
  ...(imageSize !== undefined ? { imageSize } : {}),
  // What "hide controls" leaves of a card.
  ...(values.bare ? { controls: false } : {}),
  hasImage: (file: string) => existsSync(path.join(root, file)),
}
if (values.price) {
  const prices = samplePrices(data)
  const preview = {
    ...options,
    userId: "12345678901234567890",
    loadPrices: () => Promise.resolve(prices),
  }
  const reply =
    values.control === undefined
      ? await replyToPriceQuery(data, values.query ?? "", preview)
      : await replyToPriceControl(data, values.control, values.select, preview)
  // The message fields Discord gets (private, Components V2) plus the file to attach.
  console.log(
    JSON.stringify(
      reply
        ? [
            {
              flags: (1 << 6) | (1 << 15),
              components: replyLayout(reply),
              allowed_mentions: reply.allowed_mentions,
              ...(reply.image ? { image: reply.image } : {}),
            },
          ]
        : [],
      null,
      2,
    ),
  )
  process.exit(reply ? 0 : 1)
}
const control = values.control === undefined ? undefined : decodeCustomId(values.control)
// A language button of a list of candidates carries the query, not a card.
const list = values.control === undefined ? null : decodeListId(values.control)
const replies =
  values.control !== undefined
    ? list
      ? [await replyToListControl(data, list, options)]
      : control
        ? [
            await replyToState(data, control, {
              ...options,
              origin: control.origin,
              // A control says how the image is drawn.
              ...(control.imageSize !== undefined ? { imageSize: control.imageSize } : {}),
            }),
          ]
        : []
    : values.query !== undefined
      ? [await replyToQuery(data, values.query, options)]
      : await repliesToMessage(data, positionals.join(" "), options)
// The flag of a Components V2 message, as the bot sends these.
console.log(
  JSON.stringify(
    replies.map((reply) => ({ flags: 1 << 15, ...reply })),
    null,
    2,
  ),
)
process.exit(0)
