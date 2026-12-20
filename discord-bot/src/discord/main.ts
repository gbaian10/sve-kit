import { access } from "node:fs/promises"
import path from "node:path"
import { parseArgs } from "node:util"

import {
  type APIEmoji,
  Client,
  Events,
  GatewayIntentBits,
  MessageFlags,
  REST,
  Routes,
} from "discord.js"

import { directoryFetcher, diskCachedFetcher } from "../data/fetcher"
import { type CardData, loadCardData } from "../data/load"
import { type EmojiTable, emojiTable, NO_EMOJI } from "../reply/emoji"
import { stringsOf } from "../reply/strings"
import { COMMANDS } from "./commands"
import { type BotConfig, ConfigError, defaultConfigPath, loadConfig } from "./config"
import { EMOJI_COUNT, syncEmojis } from "./emoji-sync"
import { createHandlers, localeLang } from "./handlers"
import { log, report, reportStart, type StartStep } from "./log"

// Gateway adapter: turns Discord events into calls on the core and sends back what it returns.
//   main.mjs [--env <file>]            connect and answer
//   main.mjs register [--env <file>]   register the slash commands, upload the emojis
//   main.mjs check [--env <file>]      load the settings and the data, then exit

const BASE = "https://export.invalid/root"

async function loadData(config: BotConfig): Promise<CardData> {
  // A root that is not there reads as a snapshot that is missing every file; say it is the
  // setting instead.
  try {
    await access(path.join(config.exportRoot, "snapshots"))
  } catch (error) {
    throw new ConfigError("EXPORT_ROOT has no snapshots directory that can be read", {
      cause: error,
    })
  }
  const local = directoryFetcher(BASE, config.exportRoot)
  return loadCardData(BASE, {
    fetch: config.cacheDir === null ? local : diskCachedFetcher(local, config.cacheDir),
    entry: config.entry,
  })
}

async function ownedEmojis(rest: REST, config: BotConfig): Promise<APIEmoji[]> {
  const listed = (await rest.get(Routes.applicationEmojis(config.applicationId))) as {
    items: APIEmoji[]
  }
  return listed.items
}

/** The icons for replies. Without them (not uploaded yet, or the list fails) replies use text. */
async function loadEmojis(config: BotConfig): Promise<EmojiTable> {
  try {
    const table = emojiTable(await ownedEmojis(new REST().setToken(config.token), config))
    log("emojis-loaded", { count: table.size })
    return table
  } catch (error) {
    report("emojis-unavailable", error)
    return NO_EMOJI
  }
}

async function register(config: BotConfig): Promise<void> {
  const rest = new REST().setToken(config.token)
  // A bulk overwrite: the list sent becomes the whole list of global commands.
  await rest.put(Routes.applicationCommands(config.applicationId), { body: COMMANDS })
  log("commands-registered", { count: COMMANDS.length })
  const emojis = Routes.applicationEmojis(config.applicationId)
  // Last, and after the commands: uploading takes a while, and replies work without icons.
  log("emojis-syncing", { count: EMOJI_COUNT })
  const synced = await syncEmojis({
    list: async () =>
      (await ownedEmojis(rest, config)).flatMap((emoji) =>
        emoji.id !== null && emoji.name !== null ? [{ id: emoji.id, name: emoji.name }] : [],
      ),
    create: (name, image) => rest.post(emojis, { body: { name, image } }),
    remove: (id) => rest.delete(Routes.applicationEmoji(config.applicationId, id)),
  })
  log("emojis-synced", synced)
}

function connect(config: BotConfig, data: CardData, emoji: EmojiTable): Promise<void> {
  const { onMessage, onInteraction, leaveIfUnlisted } = createHandlers(config, data, emoji)
  const client = new Client({
    intents: [
      GatewayIntentBits.Guilds,
      GatewayIntentBits.GuildMessages,
      GatewayIntentBits.MessageContent,
    ],
  })

  client.once(Events.ClientReady, (ready) => {
    log("ready", {
      guilds: ready.guilds.cache.size,
      prices: Number(config.priceSource !== null),
    })
    for (const guild of ready.guilds.cache.values()) leaveIfUnlisted(guild)
  })
  client.on(Events.GuildCreate, leaveIfUnlisted)
  client.on(Events.MessageCreate, (message) => {
    onMessage(message).catch((error: unknown) => {
      report("message-failed", error)
    })
  })
  client.on(Events.InteractionCreate, (interaction) => {
    onInteraction(interaction).catch(async (error: unknown) => {
      report("interaction-failed", error)
      if (!interaction.isRepliable() || interaction.replied || interaction.deferred) return
      const fallback = interaction.reply({
        content: stringsOf(localeLang(interaction.locale)).failed,
        flags: MessageFlags.Ephemeral,
      })
      try {
        await fallback
      } catch {
        // The original interaction failure has already been logged.
      }
    })
  })
  client.on(Events.Error, (error) => {
    report("client-error", error)
  })
  for (const signal of ["SIGINT", "SIGTERM"] as const)
    process.once(signal, () => {
      void client.destroy().finally(() => process.exit(0))
    })
  return client.login(config.token).then(() => undefined)
}

/** The step `main` is at, for the line that reports a failed start. */
let step: StartStep = "settings"

async function main(): Promise<void> {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: { env: { type: "string" } },
  })
  const command = positionals[0] ?? "run"
  if (!["run", "register", "check"].includes(command) || positionals.length > 1) {
    console.error("usage: main [run|register|check] [--env <settings file>]")
    process.exit(2)
  }
  const config = loadConfig(values.env ?? process.env["SVEKIT_BOT_ENV"] ?? defaultConfigPath())
  if (command === "register") {
    step = "register"
    await register(config)
    process.exit(0)
  }
  step = "data"
  const started = performance.now()
  const data = await loadData(config)
  log("data-loaded", {
    cards: data.records.list.length,
    ms: Math.round(performance.now() - started),
  })
  if (command === "check") {
    log("check-ok", {
      guilds: config.guildIds.size,
      channels: config.channelIds?.size ?? 0,
      users: config.userIds.size,
      // Whether the settings name a source of quotes: without one `/sve-price` only says so.
      prices: Number(config.priceSource !== null),
    })
    process.exit(0)
  }
  step = "connect"
  await connect(config, data, await loadEmojis(config))
}

main().catch((error: unknown) => {
  // A failed start must not loop: say why once and stop. What a settings error says was
  // written in `config.ts`, which names the setting and never its value.
  if (error instanceof ConfigError) reportStart("settings-failed", error, step, error.message)
  else reportStart("start-failed", error, step)
  process.exit(1)
})
