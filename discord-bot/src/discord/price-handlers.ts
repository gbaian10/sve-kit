import {
  ApplicationIntegrationType,
  type AutocompleteInteraction,
  type ButtonInteraction,
  type ChatInputCommandInteraction,
  type Interaction,
  type InteractionEditReplyOptions,
  MessageFlags,
  type StringSelectMenuInteraction,
} from "discord.js"

import type { TextLang } from "../../../web/src/domain/search"
import type { CardData } from "../data/load"
import {
  isPriceControl,
  type PriceReply,
  pricesOff,
  readPriceControl,
  replyLayout,
} from "../price/preview"
import { replyToPriceCommand, replyToPriceControl, replyToPriceState } from "../price/respond"
import { type PriceTiming, type PrivatePrices, privatePriceReader } from "../price/source"
import { type CardState, decodeCustomId } from "../reply/custom-id"
import type { Reply } from "../reply/message"
import { stringsOf } from "../reply/strings"
import { type RespondOptions, suggestCards } from "../respond"
import { PRICE_COMMAND_NAME } from "./commands"
import { allowsGuild, type BotConfig, type InteractionSource } from "./config"
import { log, report, type Stopwatch, type Upload } from "./log"

// Keep quote data private in both Discord replies and logs.

interface PriceSource extends Omit<InteractionSource, "component"> {
  /** The guild whose install authorized the interaction (key 0), absent without one. */
  readonly guildInstallId: string | undefined
}

/**
 * Which allow list lets a price preview through, or null when neither does.
 *
 * An allowed guild shows prices to all its members, through the install of that guild.
 * Anywhere else, and in an allowed guild the bot is not installed in, the app is only there
 * through a user install: the person asking must be an allowed user running their own. A
 * control is asked the same as the command, so an id copied from an old preview opens nothing.
 */
function authorizesPrice(config: BotConfig, source: PriceSource): "guild" | "user" | null {
  if (allowsGuild(config, source.guildId) && source.guildInstallId === source.guildId)
    return "guild"
  return config.userIds.has(source.userId) && source.installerId === source.userId ? "user" : null
}

function sourceOf(interaction: PriceInteraction): PriceSource {
  return {
    guildId: interaction.guildId,
    userId: interaction.user.id,
    guildInstallId:
      interaction.authorizingIntegrationOwners[ApplicationIntegrationType.GuildInstall],
    installerId: interaction.authorizingIntegrationOwners[ApplicationIntegrationType.UserInstall],
  }
}

/** Reads the quotes of a family of sets, reporting how long each stage took. */
export type PriceReader = (
  family: string | undefined,
  timing: PriceTiming,
) => Promise<PrivatePrices>

/** The reader for the source the settings name; null when they name none. */
export function priceReader(config: BotConfig): PriceReader | null {
  const source = config.priceSource
  if (source === null) return null
  return privatePriceReader(source, {
    indexTtlMs: config.priceIndexTtlMs,
    refreshIndex: true,
    maxBytes: config.priceCacheBytes,
    // How full the memory is, to tune its limits by: numbers only.
    report: (state) => {
      log("price-cache", {
        lookups: state.lookups,
        files: state.files,
        bytes: state.bytes,
        dropped_lru: state.droppedLru,
        dropped_unlisted: state.droppedUnlisted,
        too_large: state.tooLarge,
      })
    },
  })
}

type PriceInteraction =
  | AutocompleteInteraction
  | ChatInputCommandInteraction
  | ButtonInteraction
  | StringSelectMenuInteraction

function cardPriceState(customId: string): CardState | null {
  const state = decodeCustomId(customId)
  return state?.action === "price" ? state : null
}

function priceInteraction(interaction: Interaction): PriceInteraction | null {
  if (interaction.isChatInputCommand() || interaction.isAutocomplete())
    return interaction.commandName === PRICE_COMMAND_NAME ? interaction : null
  if (interaction.isButton() && cardPriceState(interaction.customId) !== null) return interaction
  return (interaction.isButton() || interaction.isStringSelectMenu()) &&
    isPriceControl(interaction.customId)
    ? interaction
    : null
}

export interface PriceContext {
  readonly config: BotConfig
  readonly data: CardData
  /** What every reply is drawn with: the site, the images, the emojis. */
  readonly base: RespondOptions
  readonly upload: (reply: Pick<Reply, "image">, watch: Stopwatch) => Promise<Upload[]>
  /** Null answers that prices are switched off. */
  readonly readPrices: PriceReader | null
  /** The card handler applies the installation rules for card replies. */
  readonly openCard: (
    interaction: ButtonInteraction,
    state: CardState,
    watch: Stopwatch,
  ) => Promise<void>
}

/** The quotes a shown preview was drawn from, by message: another order needs no download. */
interface LoadedPrices {
  readonly family: string | undefined
  readonly prices: Extract<PrivatePrices, { book: unknown }>
  // The reader can use an index that was checked before the preview loaded its quotes.
  readonly loadedAt: number
}

/** How long quotes are drawn from again as they are; older ones are read anew. */
const HELD_MS = 5 * 60_000

type Edit = (payload: InteractionEditReplyOptions) => Promise<{ id: string }>

export function createPriceHandler({
  config,
  data,
  base,
  upload,
  readPrices,
  openCard,
}: PriceContext) {
  const shown = new Map<string, LoadedPrices>()
  const latestEdits = new Map<string, symbol>()
  const edits = new Map<string, Promise<void>>()
  const fresh = (held: LoadedPrices) => Date.now() - held.loadedAt < HELD_MS

  // A Discord edit already in flight cannot be cancelled. Send the edits of a message in order.
  async function editInOrder(messageId: string, work: () => Promise<void>): Promise<void> {
    const previous = edits.get(messageId) ?? Promise.resolve()
    const next = previous.then(work, work)
    edits.set(messageId, next)
    try {
      await next
    } finally {
      if (edits.get(messageId) === next) edits.delete(messageId)
    }
  }

  // The core writes the API's JSON with its own minimal types; discord.js sends it as is.
  const edited = (reply: PriceReply, files: Upload[] = []): InteractionEditReplyOptions => ({
    flags: MessageFlags.IsComponentsV2,
    components: replyLayout(reply) as unknown as NonNullable<
      InteractionEditReplyOptions["components"]
    >,
    files,
    attachments: [],
    allowedMentions: { parse: [] },
  })

  /** Shows a preview, and holds what it was drawn from for the buttons under it. */
  async function publish(
    edit: Edit,
    reply: PriceReply,
    watch: Stopwatch,
    loaded: LoadedPrices | undefined,
  ): Promise<void> {
    const files = await upload(reply, watch)
    const message = await watch.time("edit", () => edit(edited(reply, files)))
    // Nothing takes a preview down, so what is held is dropped by its age instead.
    for (const [id, held] of shown) if (!fresh(held)) shown.delete(id)
    if (loaded && fresh(loaded)) shown.set(message.id, loaded)
    else shown.delete(message.id)
  }

  /** Answers an interaction about prices; false leaves any other to the caller. */
  return async function onPrice(
    event: Interaction,
    lang: TextLang,
    watch: Stopwatch,
    started: number,
  ): Promise<boolean> {
    const interaction = priceInteraction(event)
    if (!interaction) return false
    if (interaction.isAutocomplete()) await suggest(interaction, lang)
    else await answer(interaction, lang, watch, started)
    return true
  }

  async function suggest(interaction: AutocompleteInteraction, lang: TextLang): Promise<void> {
    // Keep the price command's access policy even when only public card names would be shown.
    if (authorizesPrice(config, sourceOf(interaction)) === null) {
      log("price-denied")
      await interaction.respond([])
      return
    }
    await interaction.respond(
      suggestCards(data, interaction.options.getFocused(), { defaultLang: lang }),
    )
  }

  async function answer(
    interaction: Exclude<PriceInteraction, AutocompleteInteraction>,
    lang: TextLang,
    watch: Stopwatch,
    started: number,
  ): Promise<void> {
    const userId = interaction.user.id
    const whisper = (content: string) =>
      interaction.reply({ content, flags: MessageFlags.Ephemeral })
    const opened = interaction.isButton() ? cardPriceState(interaction.customId) : null
    try {
      const install = authorizesPrice(config, sourceOf(interaction))
      // Refused before anything is read: no quotes are loaded for someone not allowed.
      if (install === null) {
        log("price-denied")
        await whisper(stringsOf(lang).notOpen)
        return
      }
      const selection = interaction.isStringSelectMenu() ? (interaction.values[0] ?? "") : undefined
      let control: ReturnType<typeof readPriceControl> = null
      if (!interaction.isChatInputCommand() && opened === null) {
        control = readPriceControl(interaction.customId, selection)
        if (
          !interaction.message.flags.has(MessageFlags.Ephemeral) ||
          (control && control.state.userId !== userId)
        ) {
          await whisper(stringsOf(lang).notOpen)
          return
        }
        if (!control) {
          await whisper(stringsOf(lang).botUpdated)
          return
        }
      }
      if (readPrices === null) {
        log("price-off")
        await whisper(pricesOff(lang))
        return
      }
      // A button on a shown preview orders the same quotes another way, so it draws from
      // what that preview loaded a moment ago; a new look-up, another printing and a press
      // long after read them afresh.
      const drawnFrom: { loaded: LoadedPrices | undefined } = { loaded: undefined }
      const options = {
        ...base,
        userId,
        defaultLang: lang,
        shopOrder: config.priceShopOrder,
        loadPrices: async (family: string | undefined) => {
          const held =
            interaction.isButton() && opened === null
              ? shown.get(interaction.message.id)
              : undefined
          if (held !== undefined && held.family === family && fresh(held)) {
            watch.add("price_kept", 1)
            drawnFrom.loaded = held
            return held.prices
          }
          const result = await watch.time("price", () =>
            readPrices(family, (stage, ms, bytes, via) => {
              watch.add(`price_${stage}_ms`, ms)
              if (bytes !== undefined) watch.add(`price_${stage}_bytes`, bytes)
              // Counts by how the file came, so the log shows how often memory answered.
              if (via !== undefined) watch.add(`price_${stage}_${via}`, 1)
            }),
          )
          if ("failure" in result) log(`price-source-${result.failure}`)
          else drawnFrom.loaded = { family, prices: result, loadedAt: Date.now() }
          return result
        },
      }
      // How long each stage took: numbers alone, never a price, a shop or an address.
      const done = (event: string) => {
        log(event, {
          user_install: Number(install === "user"),
          ...watch.spans,
          ms: Math.round(performance.now() - started),
        })
      }
      const edit: Edit = (payload) => interaction.editReply(payload)
      const preview = async (event: string, draw: () => Promise<PriceReply>) => {
        await watch.time("defer", () => interaction.deferReply({ flags: MessageFlags.Ephemeral }))
        const reply = await watch.time("draw", draw)
        await publish(edit, reply, watch, drawnFrom.loaded)
        done(event)
      }
      if (interaction.isChatInputCommand()) {
        const query = interaction.options.getString("query", true)
        await preview("price-command", () => replyToPriceCommand(data, query, options))
        return
      }
      if (opened !== null) {
        await preview("price-card", () => replyToPriceState(data, opened, options))
        return
      }
      if (control?.state.action === "card" && interaction.isButton()) {
        const { intId, lang: cardLang, face } = control.state
        await openCard(interaction, { intId, lang: cardLang, face }, watch)
        done("price-view-card")
        return
      }
      const messageId = interaction.message.id
      const turn = Symbol()
      latestEdits.set(messageId, turn)
      try {
        await watch.time("defer", () => interaction.deferUpdate())
        const reply = await watch.time("draw", () =>
          replyToPriceControl(data, interaction.customId, selection, options),
        )
        // A later press on the same message has taken over; its drawing is the one to show.
        if (latestEdits.get(messageId) !== turn) return
        if (reply) {
          await editInOrder(messageId, async () => {
            if (latestEdits.get(messageId) !== turn) return
            await publish(edit, reply, watch, drawnFrom.loaded)
            done("price-control")
          })
        } else
          await interaction.followUp({
            content: stringsOf(lang).dataUpdated,
            flags: MessageFlags.Ephemeral,
          })
      } finally {
        if (latestEdits.get(messageId) === turn) latestEdits.delete(messageId)
      }
    } catch (error) {
      // Which stage failed and with what code; the message can include the attempted payload.
      report("price-interaction-failed", error)
      const failure = { content: stringsOf(lang).failed, flags: MessageFlags.Ephemeral } as const
      if (interaction.deferred || interaction.replied)
        await interaction.followUp(failure).catch(() => undefined)
      else await interaction.reply(failure).catch(() => undefined)
    }
  }
}
