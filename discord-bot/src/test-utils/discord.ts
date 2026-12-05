import { fileURLToPath } from "node:url"
import type { Interaction, Message } from "discord.js"
import { type MockInstance, vi } from "vitest"

import { directoryFetcher } from "../data/fetcher"
import { type CardData, loadCardData } from "../data/load"
import { CARD_COMMAND_NAME } from "../discord/commands"
import { type BotConfig, readConfig } from "../discord/config"
import { parseEnv } from "../env-file"
import type { Reply } from "../reply/message"
import { rowsOf, titleOf } from "./layout"

// Stand-ins for discord.js objects: only the members the handlers read exist, so a new
// dependency on the library shows up as a failing test.

export const FIXTURE_ROOT = fileURLToPath(
  new URL("../../../web/fixtures/snapshot", import.meta.url),
)
const BASE = "https://export.invalid/root"
export const GUILD = "111111111111111111"
export const STRANGER = "222222222222222222"
export const CHANNEL = "333333333333333333"
export const ASKER = "555555555555555555"
export const OTHER = "666666666666666666"

/** web's committed synthetic snapshot, read the way the bot reads a local export root. */
export const loadFixture = (): Promise<CardData> =>
  loadCardData(BASE, { fetch: directoryFetcher(BASE, FIXTURE_ROOT), entry: "index" })

/** Settings that list one guild and one user, plus the lines a test adds. */
export const settings = (extra = ""): BotConfig =>
  readConfig(
    parseEnv(
      `DISCORD_TOKEN=synthetic\nDISCORD_APPLICATION_ID=444444444444444444\n` +
        `ALLOWED_GUILD_IDS=${GUILD}\nALLOWED_USER_IDS=${ASKER}\nEXPORT_ROOT=${FIXTURE_ROOT}\n` +
        `SITE_URL=https://site.invalid\n${extra}`,
    ),
    "/home/someone",
  )

/** What a handler passes to discord.js: a Components V2 message, or a line of plain content. */
export interface Sent {
  content?: string | null
  embeds?: unknown[]
  components: unknown[]
  files: { attachment: Buffer; name: string }[]
  attachments?: unknown[]
  allowedMentions: { parse: string[]; repliedUser?: boolean }
  flags?: number
}
/** Message flags: a Components V2 message, and one only its reader sees. */
export const V2 = 1 << 15
export const HIDDEN = 1 << 6
/** The message that was sent, read as the reply the core drew. */
export const drawn = (body: Sent): Reply => ({
  components: body.components as Reply["components"],
  allowed_mentions: { parse: [] },
})
export const title = (body: Sent) => titleOf(drawn(body))
export const controls = (body: Sent) => rowsOf(drawn(body)).flatMap((row) => row.components)

export function message(content: string, over: Record<string, unknown> = {}) {
  const reply = vi.fn((_: Sent) => Promise.resolve())
  const fake = {
    author: { bot: false, id: ASKER },
    guildId: GUILD,
    channelId: CHANNEL,
    channel: { isThread: () => false, parentId: null },
    content,
    inGuild: () => true,
    reply,
    ...over,
  }
  return { fake: fake as unknown as Message, reply }
}

export type Kind = "autocomplete" | "command" | "button" | "select"
export function interaction(kind: Kind, over: Record<string, unknown> = {}) {
  const calls = {
    respond: vi.fn((_: { name: string; value: string }[]) => Promise.resolve()),
    reply: vi.fn((_: Sent) => Promise.resolve()),
    update: vi.fn((_: Sent) => Promise.resolve()),
  }
  const fake = {
    guildId: GUILD,
    locale: "zh-TW",
    user: { id: ASKER },
    commandName: CARD_COMMAND_NAME,
    // In a guild the bot is in, Discord names the guild's install; no user install is involved
    // unless a test says so.
    authorizingIntegrationOwners: { 0: GUILD },
    // The message a control sits on: public and drawn by this version unless a test says so.
    message: { flags: { has: (flag: number) => flag === V2 }, components: [], attachments: [] },
    isMessageComponent: () => kind === "button" || kind === "select",
    isRepliable: () => kind !== "autocomplete",
    isAutocomplete: () => kind === "autocomplete",
    isChatInputCommand: () => kind === "command",
    isButton: () => kind === "button",
    isStringSelectMenu: () => kind === "select",
    ...calls,
    ...over,
  }
  return { fake: fake as unknown as Interaction, ...calls }
}
/** A control pressed on a reply only its reader sees. */
export const onPrivate = {
  message: {
    flags: { has: (flag: number) => flag === V2 || flag === HIDDEN },
    components: [],
    attachments: [],
  },
}
export const sent = (call: { mock: { calls: [Sent][] } }, index = 0): Sent => {
  const args = call.mock.calls[index]
  if (!args) throw new Error("nothing was sent")
  return args[0]
}

/** The lines logged for an event, as the objects that were written. */
export const logged = (quiet: MockInstance<typeof console.log>, event: string) =>
  quiet.mock.calls
    .map(([line]) => JSON.parse(String(line)) as Record<string, unknown>)
    .filter((line) => line["event"] === event)

/** Besides what happened and when, a line holds numbers only. */
export const numbersOnly = (line: Record<string, unknown>, words: readonly string[]) => {
  for (const [key, value] of Object.entries(line))
    if ((typeof value === "string") !== words.includes(key))
      throw new Error(`the log line carries ${key} as a ${typeof value}`)
}
