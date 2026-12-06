import { readFileSync, statSync } from "node:fs"
import { homedir } from "node:os"
import path from "node:path"

import type { TextLang } from "../../../web/src/domain/search"
import { parseEnv } from "../env-file"
import { DEFAULT_CACHE_MIB, DEFAULT_INDEX_TTL_SECONDS, type PriceSource } from "../price/source"

// Settings and secrets live in one file outside the repository (owner-only permissions). Nothing
// here prints a value: error messages name the key that is wrong, never what it holds.

export interface BotConfig {
  readonly token: string
  readonly applicationId: string
  /** The only guilds the bot answers in; it leaves any other. */
  readonly guildIds: ReadonlySet<string>
  /**
   * The users whose own install of the app is answered outside those guilds (other servers, DMs,
   * group DMs). Empty means user installs are not served.
   */
  readonly userIds: ReadonlySet<string>
  /** When set, `[[…]]` is answered only in these channels (and threads under them). */
  readonly channelIds: ReadonlySet<string> | null
  /** Local export root: the directory holding `snapshots/` and `images/`. */
  readonly exportRoot: string
  readonly entry: "preview" | "index"
  readonly cacheDir: string | null
  readonly siteUrl: string | null
  /** Where the private quotes are read from; null leaves the price preview switched off. */
  readonly priceSource: PriceSource | null
  /**
   * The shops of a price preview in the order to list them shop by shop, by id or by name.
   * The names are private data, so the list lives here and not in the repository.
   */
  readonly priceShopOrder: readonly string[]
  /** How long the price index is used before the site is asked again, in milliseconds. */
  readonly priceIndexTtlMs: number
  /** The most bytes of price files held in memory, as downloaded. */
  readonly priceCacheBytes: number
  readonly defaultLang: TextLang
}

export class ConfigError extends Error {}

const SNOWFLAKE = /^\d{15,20}$/u
const LANGS: Record<string, TextLang> = { "zh-Hant": "zh-Hant", zh: "zh-Hant", ja: "ja", en: "en" }

function idList(values: Map<string, string>, key: string): Set<string> {
  const ids = (values.get(key) ?? "").split(/[\s,]+/u).filter((id) => id !== "")
  if (ids.some((id) => !SNOWFLAKE.test(id)))
    throw new ConfigError(`${key} must be a comma-separated list of Discord ids`)
  return new Set(ids)
}

function configuredOrigin(
  values: Map<string, string>,
  key: "PRICE_ORIGIN" | "SITE_URL",
): string | null {
  const value = values.get(key)
  if (!value) return null
  const url = URL.parse(value)
  if (
    !url ||
    (url.protocol !== "https:" && !(key === "SITE_URL" && url.protocol === "http:")) ||
    url.href !== url.origin + "/"
  )
    throw new ConfigError(
      `${key} must be ${key === "PRICE_ORIGIN" ? "an HTTPS origin" : "an HTTP or HTTPS origin"}`,
    )
  return url.origin
}

function wholeNumber(values: Map<string, string>, key: string, fallback: number): number {
  const value = values.get(key) ?? ""
  if (value === "") return fallback
  if (!/^\d{1,6}$/u.test(value))
    throw new ConfigError(`${key} must be a whole number written with one to six digits`)
  return Number(value)
}

/** Settings from the parsed file. `home` resolves a leading `~/` in paths. */
export function readConfig(values: Map<string, string>, home: string): BotConfig {
  const required = (key: string): string => {
    const value = values.get(key) ?? ""
    if (value === "") throw new ConfigError(`${key} is missing`)
    return value
  }
  const location = (value: string): string =>
    path.resolve(value.startsWith("~/") ? path.join(home, value.slice(2)) : value)
  const applicationId = required("DISCORD_APPLICATION_ID")
  if (!SNOWFLAKE.test(applicationId))
    throw new ConfigError("DISCORD_APPLICATION_ID must be a Discord id")
  const guildIds = idList(values, "ALLOWED_GUILD_IDS")
  if (guildIds.size === 0) throw new ConfigError("ALLOWED_GUILD_IDS is missing")
  const channelIds = idList(values, "ALLOWED_CHANNEL_IDS")
  const entry = values.get("SNAPSHOT_ENTRY") ?? "preview"
  if (entry !== "preview" && entry !== "index")
    throw new ConfigError("SNAPSHOT_ENTRY must be preview or index")
  const language = values.get("DEFAULT_LANG") ?? "zh-Hant"
  const defaultLang = Object.hasOwn(LANGS, language) ? LANGS[language] : undefined
  if (defaultLang === undefined) throw new ConfigError("DEFAULT_LANG must be zh-Hant, ja or en")
  const siteUrl = configuredOrigin(values, "SITE_URL")
  const cacheDir = values.get("CACHE_DIR") ?? ""
  const priceOrigin = configuredOrigin(values, "PRICE_ORIGIN")
  const priceAccessFile = values.get("PRICE_ACCESS_FILE") ?? ""
  // Half a source would look switched on and fail on every look-up.
  if ((priceOrigin === null) !== (priceAccessFile === ""))
    throw new ConfigError("PRICE_ORIGIN and PRICE_ACCESS_FILE must be set together")
  return {
    token: required("DISCORD_TOKEN"),
    applicationId,
    guildIds,
    userIds: idList(values, "ALLOWED_USER_IDS"),
    channelIds: channelIds.size > 0 ? channelIds : null,
    exportRoot: location(required("EXPORT_ROOT")),
    entry,
    cacheDir: cacheDir === "" ? null : location(cacheDir),
    siteUrl,
    priceSource:
      priceOrigin === null ? null : { origin: priceOrigin, accessFile: location(priceAccessFile) },
    priceShopOrder: (values.get("PRICE_SHOP_ORDER") ?? "")
      .split(",")
      .map((shop) => shop.trim())
      .filter((shop) => shop !== ""),
    priceIndexTtlMs:
      wholeNumber(values, "PRICE_INDEX_TTL_SECONDS", DEFAULT_INDEX_TTL_SECONDS) * 1000,
    priceCacheBytes: wholeNumber(values, "PRICE_CACHE_MIB", DEFAULT_CACHE_MIB) * 1024 * 1024,
    defaultLang,
  }
}

export function defaultConfigPath(): string {
  return path.join(homedir(), ".config", "svekit-bot", "dev.env")
}

/** Reads the settings file, refusing one that other users of the machine could read. */
export function loadConfig(file: string): BotConfig {
  let mode: number
  let text: string
  try {
    mode = statSync(file).mode
    text = readFileSync(file, "utf8")
  } catch (error) {
    throw new ConfigError("cannot read the settings file", { cause: error })
  }
  if ((mode & 0o077) !== 0)
    throw new ConfigError("the settings file holds the bot token: run chmod 600 on it first")
  return readConfig(parseEnv(text), homedir())
}

export function allowsGuild(config: BotConfig, guildId: string | null | undefined): boolean {
  return typeof guildId === "string" && config.guildIds.has(guildId)
}

/** Whether `[[…]]` is answered in a channel; a thread counts as its parent channel too. */
export function answersIn(
  config: BotConfig,
  channelId: string,
  parentId: string | null = null,
): boolean {
  if (config.channelIds === null) return true
  return config.channelIds.has(channelId) || (parentId !== null && config.channelIds.has(parentId))
}

export interface InteractionSource {
  readonly guildId: string | null
  /** The user who triggered the interaction. */
  readonly userId: string
  /**
   * The user whose install authorized the interaction (`authorizing_integration_owners` key 1),
   * absent when no user install is involved.
   */
  readonly installerId: string | undefined
  /** A button or select: the person pressing it need not be the one who installed the app. */
  readonly component: boolean
}

/**
 * Which allow list lets an interaction through, or null when neither does.
 *
 * An allowed guild serves everyone in it. Anywhere else the app is only there through a user
 * install, which must belong to an allowed user. A command is always run by its installer; a
 * control on the answer may be pressed by anyone who sees it, so there the installer decides.
 */
export function authorizes(config: BotConfig, source: InteractionSource): "guild" | "user" | null {
  if (allowsGuild(config, source.guildId)) return "guild"
  if (source.installerId === undefined || !config.userIds.has(source.installerId)) return null
  return source.component || config.userIds.has(source.userId) ? "user" : null
}
