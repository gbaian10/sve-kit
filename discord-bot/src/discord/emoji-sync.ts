import { createHash } from "node:crypto"
import { existsSync } from "node:fs"
import { readFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { DesignClass } from "../../../web/src/domain/classes"
import type { NamedMarkerId } from "../../../web/src/domain/textMarkers"
import { classEmoji, EMOJI_PREFIX, emojiName } from "../reply/emoji"
import { DRAWN_EMOJIS } from "../price/badges"

// Uploading the application's emojis. The images are the site's own files under
// `web/src/assets` (the official ones are not covered by the repository's licence and are used
// by this bot only as the site uses them); nothing is copied into `discord-bot/`. The few the site has
// no image for are drawn by the bot itself (`badges.ts`). All are drawn at 128×128, the size
// Discord's documentation names for an emoji, when they are uploaded.

/** Markers the site draws with a wide label stay text here (see `reply/emoji.ts`). */
type IconMarker = Exclude<NamedMarkerId, "quick" | "ub">

// Paths under `web/src/assets`. Adding a marker to the site's parser fails the type check here
// until it gets a file (or joins the text-only ones).
const MARKER_FILES: Record<IconMarker, string> = {
  fanfare: "official/texticon/icon_fanfare.png",
  lastword: "official/texticon/icon_lastword.png",
  evolve: "official/texticon/icon_evolve.png",
  stand: "official/texticon/icon_stand.png",
  act: "official/texticon/icon_act.png",
  advancestand: "official/texticon/icon_advancestand.png",
  syokuzi: "official/texticon/icon_syokuzi.png",
  ride: "official/texticon/ride.png",
  q: "official/texticon/icon_q.png",
  power: "official/texticon/icon_power.png",
  hp: "official/texticon/icon_hp.png",
  royal: "official/texticon/icon_royal.png",
  dragon: "official/texticon/icon_dragon.png",
  elf: "official/texticon/icon_elf.png",
  witch: "official/texticon/icon_witch.png",
  nightmare: "official/texticon/icon_nightmare.png",
  neutral: "official/texticon/icon_neutral.png",
  bishop: "official/texticon/icon_bishop.png",
}
const CLASSES: readonly DesignClass[] = [
  "forest",
  "sword",
  "rune",
  "dragon",
  "abyss",
  "haven",
  "neutral",
]
const COSTS = ["00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10"]

/** The emojis taken from the site: base name and its image under `web/src/assets`. */
export const EMOJI_FILES: ReadonlyMap<string, string> = new Map([
  ...Object.entries(MARKER_FILES),
  ...COSTS.map((cost): [string, string] => [
    `cost_${String(Number(cost))}`,
    `card-labels/cost/cost-${cost}.svg`,
  ]),
  ["cost_x", "card-labels/cost/cost-x.svg"],
  ...CLASSES.map((name): [string, string] => [classEmoji(name), `official/class/${name}.svg`]),
])

/** How many emojis the bot uses: the site's images and the ones drawn here. */
export const EMOJI_COUNT = EMOJI_FILES.size + DRAWN_EMOJIS.size

const RENDERER = "@napi-rs/canvas"
const SIZE = 128
/** Discord refuses a larger emoji file. */
const MAX_BYTES = 256 * 1024
// Part of the hash, so a change in how images are drawn replaces every emoji.
const RECIPE = `png-${String(SIZE)}-1`

/** `web/src/assets`, found from wherever this file runs (source tree or the built bundle). */
export function findAssets(from = path.dirname(fileURLToPath(import.meta.url))): string {
  for (let directory = from; ; directory = path.dirname(directory)) {
    const candidate = path.join(directory, "web", "src", "assets")
    if (existsSync(path.join(candidate, "official"))) return candidate
    if (directory === path.dirname(directory))
      throw new Error("web/src/assets not found: emojis are uploaded from a repository checkout")
  }
}

/** The uploaded name for an image: its hash changes whenever the image does. */
export function nameFor(base: string, source: Uint8Array): string {
  const hash = createHash("sha256").update(RECIPE).update(source).digest("hex").slice(0, 8)
  return emojiName(base, hash)
}

/** A square PNG of the image, an SVG or a PNG, scaled to fit and centred. */
export async function renderEmoji(source: Buffer): Promise<Buffer> {
  // Loaded only here, by a name the bundler does not follow: the renderer is a native module
  // that cannot go into the single-file build, and the running bot never draws.
  const { createCanvas, loadImage } = (await import(RENDERER)) as typeof import("@napi-rs/canvas")
  const image = await loadImage(source)
  const scale = Math.min(SIZE / image.naturalWidth, SIZE / image.naturalHeight)
  const width = image.naturalWidth * scale
  const height = image.naturalHeight * scale
  const canvas = createCanvas(SIZE, SIZE)
  canvas.getContext("2d").drawImage(image, (SIZE - width) / 2, (SIZE - height) / 2, width, height)
  return canvas.toBuffer("image/png")
}

export interface OwnedEmoji {
  readonly id: string
  readonly name: string
}

/**
 * What to upload and what to delete so the application owns exactly the wanted emojis of this
 * bot. Emojis without the bot's prefix belong to someone else's use of the app and are kept.
 */
export function planEmojiSync(
  owned: readonly OwnedEmoji[],
  wanted: readonly string[],
): { readonly create: string[]; readonly remove: OwnedEmoji[] } {
  const have = new Set(owned.map((emoji) => emoji.name))
  const want = new Set(wanted)
  return {
    create: wanted.filter((name) => !have.has(name)),
    remove: owned.filter((emoji) => emoji.name.startsWith(EMOJI_PREFIX) && !want.has(emoji.name)),
  }
}

/** The calls the sync makes; the adapter supplies them over REST. */
export interface EmojiApi {
  readonly list: () => Promise<readonly OwnedEmoji[]>
  readonly create: (name: string, image: string) => Promise<unknown>
  readonly remove: (id: string) => Promise<unknown>
}

/** Uploads missing emojis and deletes outdated ones; running it again changes nothing. */
export async function syncEmojis(
  api: EmojiApi,
  assets = findAssets(),
): Promise<{ created: number; removed: number; kept: number }> {
  const sources = new Map<string, { file: string; bytes: Buffer }>()
  for (const [base, file] of EMOJI_FILES) {
    const bytes = await readFile(path.join(assets, file))
    sources.set(nameFor(base, bytes), { file, bytes })
  }
  for (const [base, svg] of DRAWN_EMOJIS) {
    const bytes = Buffer.from(svg)
    sources.set(nameFor(base, bytes), { file: `${base}.svg`, bytes })
  }
  const plan = planEmojiSync(await api.list(), [...sources.keys()])
  for (const name of plan.create) {
    const source = sources.get(name)
    if (!source) continue
    const png = await renderEmoji(source.bytes)
    if (png.length > MAX_BYTES) throw new Error(`${source.file} is too large for an emoji`)
    await api.create(name, `data:image/png;base64,${png.toString("base64")}`)
  }
  for (const emoji of plan.remove) await api.remove(emoji.id)
  return {
    created: plan.create.length,
    removed: plan.remove.length,
    kept: sources.size - plan.create.length,
  }
}
