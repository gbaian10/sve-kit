import { existsSync } from "node:fs"
import { readFile } from "node:fs/promises"
import path from "node:path"

import {
  type APIMessageTopLevelComponent,
  ApplicationIntegrationType,
  type ButtonInteraction,
  type Interaction,
  type Message,
  type MessageComponentInteraction,
  MessageFlags,
} from "discord.js"

import type { TextLang } from "../../../web/src/domain/search"
import type { CardData } from "../data/load"
import { type CardState, decodeCustomId, decodeListId, selectedState } from "../reply/custom-id"
import { type EmojiTable, NO_EMOJI } from "../reply/emoji"
import type { Reply } from "../reply/message"
import { stringsOf } from "../reply/strings"
import {
  cardOfState,
  repliesToMessage,
  replyToCommand,
  replyToListControl,
  replyToState,
  type RespondOptions,
  suggestCards,
} from "../respond"
import { CARD_COMMAND_NAME } from "./commands"
import { allowsGuild, answersIn, authorizes, type BotConfig } from "./config"
import { log, report, type Stopwatch, stopwatch, type Upload } from "./log"
import { createPriceHandler, type PriceReader, priceReader } from "./price-handlers"

// What the bot does with each Discord event. Kept apart from the connection so the decisions
// (who is answered, redraw or private copy) can be exercised without a Gateway session.

/** The user's Discord language as a card language: Chinese, Japanese, else English. */
export function localeLang(locale: string): TextLang {
  if (locale === "zh-TW" || locale === "zh-CN") return "zh-Hant"
  return locale === "ja" ? "ja" : "en"
}

export interface Handlers {
  readonly onMessage: (message: Message) => Promise<void>
  readonly onInteraction: (interaction: Interaction) => Promise<void>
  /** Leaves a guild that is not on the allow list. */
  readonly leaveIfUnlisted: (guild: { id: string; leave: () => Promise<unknown> }) => void
}

// A server can block external apps from replying publicly. Discord applies that visibility
// to user-install replies, so redraws preserve the visibility of the original reply.
export function createHandlers(
  config: BotConfig,
  data: CardData,
  emoji: EmojiTable = NO_EMOJI,
  readPrices: PriceReader | null = priceReader(config),
): Handlers {
  const plain: RespondOptions = {
    hasImage: (file) => existsSync(path.join(config.exportRoot, file)),
    emoji,
  }
  const site = config.siteUrl !== null ? { siteUrl: config.siteUrl } : {}
  // A price button would only ever say that prices are off when no source is set up.
  const inGuild: RespondOptions = {
    ...plain,
    ...site,
    ...(readPrices !== null ? { offersPrices: true } : {}),
  }
  // The image is read here rather than by discord.js, so that reading and sending are timed
  // apart.
  const upload = async (reply: Pick<Reply, "image">, watch: Stopwatch): Promise<Upload[]> => {
    const { image } = reply
    if (!image) return []
    const bytes = await watch.time("image", () =>
      readFile(path.join(config.exportRoot, image.path)),
    )
    watch.add("image_bytes", bytes.byteLength)
    return [{ attachment: bytes, name: image.name }]
  }
  // The core writes the API's JSON with its own minimal types; discord.js sends it as is.
  const layout = (reply: Reply) => reply.components as unknown as APIMessageTopLevelComponent[]
  // A card reply is a Components V2 message: no content, no embeds, everything a component.
  const created = (reply: Reply, files: Upload[], hidden = false) => ({
    flags: MessageFlags.IsComponentsV2 | (hidden ? MessageFlags.Ephemeral : 0),
    components: layout(reply),
    files,
    allowedMentions: { parse: [], repliedUser: false },
  })
  // An edit replaces everything: only the attachments it lists stay on the message.
  const edited = (reply: Reply, files: Upload[], kept: { id: string }[] = []) => ({
    flags: MessageFlags.IsComponentsV2 as const,
    components: layout(reply),
    files,
    attachments: kept,
    allowedMentions: { parse: [] },
  })
  /**
   * Redraws the message a control sits on. Most controls leave the image as it is (another
   * language, the image size, hiding the controls): the file the message already holds is then
   * kept by its id instead of being uploaded again, which is most of what an edit costs. Should
   * Discord not take that, the image is uploaded as for a new message.
   */
  async function redraw(
    interaction: MessageComponentInteraction,
    reply: Reply,
    watch: Stopwatch,
  ): Promise<void> {
    const held = interaction.message.attachments.find((item) => item.name === reply.image?.name)
    if (held) {
      try {
        await watch.time("update", () => interaction.update(edited(reply, [], [{ id: held.id }])))
        watch.add("image_kept", 1)
        return
      } catch (error) {
        report("image-keep-failed", error)
      }
    }
    const files = await upload(reply, watch)
    await watch.time("update", () => interaction.update(edited(reply, files)))
  }
  // Guild membership alone is insufficient: a listed guild can lack the bot's install.
  const drawingFor = (interaction: Interaction): RespondOptions =>
    allowsGuild(config, interaction.guildId) &&
    interaction.authorizingIntegrationOwners[ApplicationIntegrationType.GuildInstall] ===
      interaction.guildId
      ? inGuild
      : plain
  // The card of a price preview: what `/sve-card` shows there, to the presser alone, so its
  // controls redraw that private copy.
  async function openCard(
    interaction: ButtonInteraction,
    state: CardState,
    watch: Stopwatch,
  ): Promise<void> {
    const reply = await watch.time("draw", () =>
      replyToState(data, state, {
        ...drawingFor(interaction),
        userId: interaction.user.id,
        origin: state,
      }),
    )
    const files = await upload(reply, watch)
    await watch.time("reply", () => interaction.reply(created(reply, files, true)))
  }
  const onPrice = createPriceHandler({
    config,
    data,
    base: { ...plain, ...site },
    upload,
    readPrices,
    openCard,
  })

  const leaveIfUnlisted = (guild: { id: string; leave: () => Promise<unknown> }): void => {
    if (allowsGuild(config, guild.id)) return
    log("guild-left")
    guild.leave().catch((error: unknown) => {
      report("guild-leave-failed", error)
    })
  }

  async function onMessage(message: Message): Promise<void> {
    if (message.author.bot || !message.inGuild()) return
    if (!allowsGuild(config, message.guildId)) return
    const parentId = message.channel.isThread() ? message.channel.parentId : null
    if (!answersIn(config, message.channelId, parentId)) return
    if (!message.content.includes("[[")) return
    const started = performance.now()
    const watch = stopwatch()
    const replies = await watch.time("draw", () =>
      repliesToMessage(data, message.content, {
        ...inGuild,
        userId: message.author.id,
        defaultLang: config.defaultLang,
        closable: true,
      }),
    )
    for (const reply of replies) {
      const files = await upload(reply, watch)
      await watch.time("reply", () => message.reply(created(reply, files)))
    }
    if (replies.length > 0)
      log("message", {
        replies: replies.length,
        ...watch.spans,
        ms: Math.round(performance.now() - started),
      })
  }

  async function onInteraction(interaction: Interaction): Promise<void> {
    const started = performance.now()
    const watch = stopwatch()
    const lang = localeLang(interaction.locale)
    if (await onPrice(interaction, lang, watch, started)) return
    const install = authorizes(config, {
      guildId: interaction.guildId,
      userId: interaction.user.id,
      installerId: interaction.authorizingIntegrationOwners[ApplicationIntegrationType.UserInstall],
      component: interaction.isMessageComponent(),
    })
    if (install === null) {
      // Say so instead of leaving Discord's "did not respond": a missing id in the settings
      // then shows up as this line rather than as a bot that looks broken.
      log("denied")
      if (interaction.isAutocomplete()) await interaction.respond([])
      else if (interaction.isRepliable())
        await interaction.reply({ content: stringsOf(lang).notOpen, flags: MessageFlags.Ephemeral })
      return
    }
    const drawing = drawingFor(interaction)
    const done = (event: string) => {
      log(event, {
        user_install: Number(install === "user"),
        ...watch.spans,
        ms: Math.round(performance.now() - started),
      })
    }
    if (interaction.isAutocomplete()) {
      if (interaction.commandName !== CARD_COMMAND_NAME) return
      await interaction.respond(
        suggestCards(data, interaction.options.getFocused(), { defaultLang: lang }),
      )
      return
    }
    if (interaction.isChatInputCommand()) {
      if (interaction.commandName !== CARD_COMMAND_NAME) return
      const reply = await watch.time("draw", () =>
        replyToCommand(data, interaction.options.getString("query", true), {
          ...drawing,
          userId: interaction.user.id,
          defaultLang: lang,
          closable: true,
        }),
      )
      const files = await upload(reply, watch)
      await watch.time("reply", () => interaction.reply(created(reply, files)))
      done("command")
      return
    }
    if (!interaction.isButton() && !interaction.isStringSelectMenu()) return
    const list = interaction.isButton() ? decodeListId(interaction.customId) : null
    if (list) {
      // As with a card's controls: the asker's list is read in the other language where it
      // is; anyone else gets a copy of their own.
      const asker = list.userId === undefined || list.userId === interaction.user.id
      const reply = await watch.time("draw", () =>
        replyToListControl(data, list, {
          ...drawing,
          userId: interaction.user.id,
          closable: asker && !interaction.message.flags.has(MessageFlags.Ephemeral),
        }),
      )
      if (asker) await redraw(interaction, reply, watch)
      else {
        const files = await upload(reply, watch)
        await watch.time("reply", () => interaction.reply(created(reply, files, true)))
      }
      done("control")
      return
    }
    const state = interaction.isButton()
      ? decodeCustomId(interaction.customId)
      : selectedState(interaction.customId, interaction.values[0])
    if (!state) {
      await interaction.reply({
        content: stringsOf(lang).botUpdated,
        flags: MessageFlags.Ephemeral,
      })
      return
    }
    const asker = state.userId === undefined || state.userId === interaction.user.id
    // The control says how the image is drawn: the size shown, or the other one to change it.
    const imageSize = state.imageSize ?? "large"
    const whisper = (content: string) =>
      interaction.reply({ content, flags: MessageFlags.Ephemeral })
    if (state.action === "close") {
      // The card stays as it is shown; only the asker may take its controls away, for good.
      if (!asker) await whisper(stringsOf(lang).closeDenied)
      else {
        // The card is components too, so it is drawn again without the controls.
        const bare = await watch.time("draw", () =>
          cardOfState(data, state, { ...drawing, imageSize, controls: false }),
        )
        if (bare) await redraw(interaction, bare, watch)
        else await whisper(stringsOf(lang).dataUpdated)
      }
      done("control")
      return
    }
    const reply = await watch.time("draw", () =>
      replyToState(data, state, {
        ...drawing,
        userId: interaction.user.id,
        origin: state.origin,
        imageSize,
        // The asker's redraw stays as public as the message is; a copy for someone else is
        // private.
        closable: asker && !interaction.message.flags.has(MessageFlags.Ephemeral),
      }),
    )
    // Whoever asked redraws the message; anyone else gets a private copy, so nobody switches a
    // card away from the person reading it.
    // Both are interaction responses, so they work where the bot is not a member: a server it
    // was never added to, a DM, a group DM.
    if (asker) await redraw(interaction, reply, watch)
    else {
      const files = await upload(reply, watch)
      await watch.time("reply", () => interaction.reply(created(reply, files, true)))
    }
    done("control")
  }

  return { onMessage, onInteraction, leaveIfUnlisted }
}
