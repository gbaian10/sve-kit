import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

import { afterEach, beforeEach, describe, expect, it } from "bun:test"

import { parseEnv } from "../env-file"
import { allowsGuild, answersIn, authorizes, ConfigError, loadConfig, readConfig } from "./config"

const GUILD = "111111111111111111"
const OTHER = "222222222222222222"
const CHANNEL = "333333333333333333"
const OWNER = "555555555555555555"
const GUEST = "666666666666666666"
// Not a real token: the shape does not matter, only that it is never echoed.
const TOKEN = "synthetic-token-value"

const env = (extra = "") => `
# settings for the dev bot
DISCORD_TOKEN=${TOKEN}
DISCORD_APPLICATION_ID=444444444444444444
ALLOWED_GUILD_IDS=${GUILD}
EXPORT_ROOT=~/exports/root
${extra}`

describe("settings file", () => {
  it("reads the required settings and applies the defaults", () => {
    const config = readConfig(parseEnv(env()), "/home/someone")
    expect(config).toEqual({
      token: TOKEN,
      applicationId: "444444444444444444",
      guildIds: new Set([GUILD]),
      userIds: new Set(),
      channelIds: null,
      exportRoot: "/home/someone/exports/root",
      entry: "preview",
      cacheDir: null,
      siteUrl: null,
      // No source of quotes is named: the price preview stays switched off.
      priceSource: null,
      priceShopOrder: [],
      priceIndexTtlMs: 60_000,
      priceCacheBytes: 64 * 1024 * 1024,
      defaultLang: "zh-Hant",
    })
  })

  it("reads the optional settings", () => {
    const config = readConfig(
      parseEnv(
        env(
          `ALLOWED_GUILD_IDS=${GUILD}, ${OTHER}\nALLOWED_CHANNEL_IDS=${CHANNEL}\nSNAPSHOT_ENTRY=index\n` +
            `ALLOWED_USER_IDS=${OWNER}\n` +
            "CACHE_DIR=/var/cache/bot\nSITE_URL=https://site.invalid/\nDEFAULT_LANG=ja\n" +
            "PRICE_ORIGIN=https://prices.invalid/\nPRICE_ACCESS_FILE=~/keys/access.env\n" +
            "PRICE_SHOP_ORDER=卡店 B, Card Shop A,,c\n" +
            "PRICE_INDEX_TTL_SECONDS=0\nPRICE_CACHE_MIB=16",
        ),
      ),
      "/home/someone",
    )
    expect(config).toMatchObject({
      guildIds: new Set([GUILD, OTHER]),
      userIds: new Set([OWNER]),
      channelIds: new Set([CHANNEL]),
      entry: "index",
      cacheDir: "/var/cache/bot",
      siteUrl: "https://site.invalid",
      priceSource: {
        origin: "https://prices.invalid",
        accessFile: "/home/someone/keys/access.env",
      },
      // Names may hold spaces; only the commas divide them.
      priceShopOrder: ["卡店 B", "Card Shop A", "c"],
      // Zero asks the site for the index on every look-up.
      priceIndexTtlMs: 0,
      priceCacheBytes: 16 * 1024 * 1024,
      defaultLang: "ja",
    })
  })

  it("names the setting that is wrong without repeating any value", () => {
    const broken: [string, string][] = [
      [env().replace(/DISCORD_TOKEN=.*\n/u, ""), "DISCORD_TOKEN is missing"],
      [env().replace(/EXPORT_ROOT=.*\n/u, ""), "EXPORT_ROOT is missing"],
      [env().replace(/ALLOWED_GUILD_IDS=.*\n/u, ""), "ALLOWED_GUILD_IDS is missing"],
      [env("ALLOWED_GUILD_IDS=my-server"), "ALLOWED_GUILD_IDS must be"],
      [env("ALLOWED_USER_IDS=@someone"), "ALLOWED_USER_IDS must be"],
      [env("DISCORD_APPLICATION_ID=abc"), "DISCORD_APPLICATION_ID must be"],
      [env("SNAPSHOT_ENTRY=latest"), "SNAPSHOT_ENTRY must be"],
      [env("DEFAULT_LANG=constructor"), "DEFAULT_LANG must be"],
      [env("DEFAULT_LANG=fr"), "DEFAULT_LANG must be"],
      [env("SITE_URL=site.invalid"), "SITE_URL must be"],
      [env("SITE_URL=https://user:private@site.invalid/"), "SITE_URL must be"],
      // Half a source of quotes would look switched on and fail on every look-up.
      [env("PRICE_ORIGIN=https://prices.invalid"), "PRICE_ORIGIN and PRICE_ACCESS_FILE"],
      [env("PRICE_ACCESS_FILE=~/keys/access.env"), "PRICE_ORIGIN and PRICE_ACCESS_FILE"],
      [
        env("PRICE_ORIGIN=prices.invalid\nPRICE_ACCESS_FILE=~/keys/access.env"),
        "PRICE_ORIGIN must be",
      ],
      [env("PRICE_INDEX_TTL_SECONDS=1m"), "PRICE_INDEX_TTL_SECONDS must be"],
      [env("PRICE_CACHE_MIB=-1"), "PRICE_CACHE_MIB must be"],
    ]
    for (const origin of [
      "http://prices.invalid",
      "https://prices.invalid/path",
      "https://user@prices.invalid",
    ]) {
      expect(() =>
        readConfig(parseEnv(env(`PRICE_ORIGIN=${origin}\nPRICE_ACCESS_FILE=keys`)), "/"),
      ).toThrow("HTTPS origin")
    }
    for (const [text, message] of broken) {
      let thrown: unknown
      try {
        readConfig(parseEnv(text), "/home/someone")
      } catch (error) {
        thrown = error
      }
      expect(thrown).toBeInstanceOf(ConfigError)
      expect((thrown as Error).message).toContain(message)
      expect((thrown as Error).message).not.toContain(TOKEN)
    }
  })
})

describe("settings file on disk", () => {
  let directory: string
  beforeEach(async () => {
    directory = await mkdtemp(path.join(tmpdir(), "svekit-bot-"))
  })
  afterEach(async () => {
    await rm(directory, { recursive: true, force: true })
  })

  it("loads a file only its owner can read", async () => {
    const file = path.join(directory, "dev.env")
    await writeFile(file, env(), { mode: 0o600 })
    expect(loadConfig(file).token).toBe(TOKEN)
  })

  it("refuses a file other users could read, and a missing one", async () => {
    const file = path.join(directory, "dev.env")
    await writeFile(file, env())
    await chmod(file, 0o644)
    expect(() => loadConfig(file)).toThrow(/chmod 600/u)
    expect(() => loadConfig(path.join(directory, "absent.env"))).toThrow(/cannot read/u)
  })

  it("says what is wrong with the file in words of its own, without the path or a value", async () => {
    const file = path.join(directory, "dev.env")
    await writeFile(file, env())
    await chmod(file, 0o644)
    const said = (from: string) => {
      try {
        loadConfig(from)
      } catch (error) {
        return error instanceof ConfigError ? error : undefined
      }
      return undefined
    }
    expect(said(file)?.message).toBe(
      "the settings file holds the bot token: run chmod 600 on it first",
    )
    const absent = said(path.join(directory, "absent.env"))
    expect(absent?.message).toBe("cannot read the settings file")
    // Why it could not be read is kept as the cause, for the line that reports a failed start.
    expect(absent?.cause).toMatchObject({ code: "ENOENT" })
  })
})

describe("allow lists", () => {
  const config = readConfig(parseEnv(env()), "/home/someone")
  const limited = readConfig(parseEnv(env(`ALLOWED_CHANNEL_IDS=${CHANNEL}`)), "/home/someone")

  it("answers only in listed guilds; direct messages have none", () => {
    expect(allowsGuild(config, GUILD)).toBe(true)
    expect(allowsGuild(config, OTHER)).toBe(false)
    expect(allowsGuild(config, null)).toBe(false)
    expect(allowsGuild(config, undefined)).toBe(false)
  })

  it("answers [[…]] everywhere unless channels are listed, then there and in their threads", () => {
    expect(answersIn(config, OTHER)).toBe(true)
    expect(answersIn(limited, CHANNEL)).toBe(true)
    expect(answersIn(limited, OTHER)).toBe(false)
    expect(answersIn(limited, OTHER, CHANNEL)).toBe(true)
    expect(answersIn(limited, OTHER, GUILD)).toBe(false)
  })

  describe("interactions", () => {
    const open = readConfig(parseEnv(env(`ALLOWED_USER_IDS=${OWNER}`)), "/home/someone")
    const source = { guildId: null, userId: OWNER, installerId: OWNER, component: false }

    it("serves everyone in a listed guild, with or without a user install", () => {
      expect(authorizes(config, { ...source, guildId: GUILD, installerId: undefined })).toBe(
        "guild",
      )
      expect(authorizes(open, { ...source, guildId: GUILD, userId: GUEST })).toBe("guild")
    })

    it("serves a listed user's own install anywhere else: other servers, DMs, group DMs", () => {
      expect(authorizes(open, source)).toBe("user")
      expect(authorizes(open, { ...source, guildId: OTHER })).toBe("user")
    })

    it("refuses an install that is not listed, and any user install when none are listed", () => {
      expect(authorizes(open, { ...source, userId: GUEST, installerId: GUEST })).toBeNull()
      expect(authorizes(open, { ...source, guildId: OTHER, installerId: undefined })).toBeNull()
      expect(authorizes(config, source)).toBeNull()
      // A command claims an installer other than the person running it: not served.
      expect(authorizes(open, { ...source, userId: GUEST })).toBeNull()
    })

    it("lets anyone press a control on an answer a listed user's install produced", () => {
      expect(authorizes(open, { ...source, userId: GUEST, component: true })).toBe("user")
      expect(
        authorizes(open, { ...source, userId: GUEST, installerId: GUEST, component: true }),
      ).toBeNull()
    })
  })
})
