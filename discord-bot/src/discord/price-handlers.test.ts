import { afterAll, beforeAll, describe, expect, it, mock, spyOn, vi } from "bun:test"
import { DiscordAPIError } from "discord.js"

import type { CardData } from "../data/load"
import { priceControlId, readPriceControl } from "../price/preview"
import { samplePrices } from "../price/sample"
import { decodeCustomId, encodeCustomId } from "../reply/custom-id"
import {
  ASKER,
  controls,
  drawn,
  GUILD,
  HIDDEN,
  interaction,
  loadFixture,
  logged as loggedBy,
  numbersOnly,
  onPrivate,
  OTHER,
  type Sent,
  sent,
  settings,
  STRANGER,
  V2,
} from "../test-utils/discord"
import { buttonsOf, footerOf, outsideOf, selectsOf, shapeOf } from "../test-utils/layout"
import { CARD_COMMAND_NAME, COMMANDS, PRICE_COMMAND_NAME } from "./commands"
import { createHandlers } from "./handlers"

// `/sve-price` through the adapter, with made-up quotes: the real ones are private, and no
// test reads them.

let data: CardData
const quiet = spyOn(console, "log").mockReturnValue(undefined)
const logged = (event: string) => loggedBy(quiet, event)

beforeAll(async () => {
  data = await loadFixture()
})
afterAll(() => {
  quiet.mockRestore()
})

describe("/sve-price", () => {
  /** Handlers that read made-up quotes: the real ones are private, and far away. */
  const priced = () =>
    createHandlers(settings(), data, undefined, () => Promise.resolve(samplePrices(data)))
  const types = (body: Sent) => body.components.map((item) => (item as { type: number }).type)
  interface Part {
    type: number
    content?: string
    components?: { custom_id?: string; label?: string }[]
  }
  const inside = (body: Sent) => (body.components[0] as { components: Part[] }).components
  /** The row under the box. */
  const under = (body: Sent) =>
    (body.components[1] as { components: { custom_id?: string; label?: string }[] } | undefined)
      ?.components ?? []
  /** The button among the quotes that orders them the other way. */
  const sortOf = (body: Sent) =>
    inside(body)
      .flatMap((part) => (part.type === 1 ? (part.components ?? []) : []))
      .find((item) => item.label?.startsWith("改依"))
  const state = () => {
    const intId = [...data.printingByIntId].find(
      ([, { region, printingId }]) =>
        data.regions[region].catalog.summary(printingId)?.cardNo === "BP01-030",
    )?.[0]
    if (intId === undefined) throw new Error("BP01-030 is not in the fixture")
    return { intId, lang: "zh-Hant", face: 0 } as const
  }
  const cardPriceId = (asker = ASKER) =>
    encodeCustomId({ action: "price", ...state(), origin: state(), userId: asker })
  /** A card reply everyone sees. */
  const onPublic = {
    message: {
      id: "9",
      flags: { has: (flag: number) => flag === V2 },
      components: [],
      attachments: [],
    },
  }

  it("answers with one private Components V2 message, whatever else is typed", async () => {
    const editReply = mock((_: Sent) => Promise.resolve({ id: "1" }))
    const deferReply = mock((_: { flags: number }) => Promise.resolve())
    const command = interaction("command", {
      commandName: PRICE_COMMAND_NAME,
      options: { getString: (name: string) => (name === "query" ? "BP01-030" : null) },
      deferReply,
      editReply,
    })
    await priced().onInteraction(command.fake)
    expect(deferReply.mock.calls[0]?.[0].flags).toBe(HIDDEN)
    const body = sent(editReply)
    expect(body.flags).toBe(V2)
    // The container, and under it the row with the link to the site.
    expect(types(body)).toEqual([17, 1])
    expect(body.embeds).toBeUndefined()
    expect(body.content).toBeUndefined()
    expect(inside(body).some((part) => part.content?.includes("Sample Shop A"))).toBe(true)
  })

  it("has the query as its only option, as /sve-card does, with its autocomplete", () => {
    const price = COMMANDS.find((command) => command.name === PRICE_COMMAND_NAME)
    expect(price?.options.map((option) => option.name)).toEqual(["query"])
    expect(price?.options[0].autocomplete).toBe(true)
  })

  it("suggests what /sve-card suggests while typing, and prices the card picked", async () => {
    const handlers = priced()
    for (const [query, number] of [
      ["試作龍", "BP01-030"],
      ["BP01EN-030", "BP01EN-030"],
    ] as const) {
      const typing = (commandName: string) =>
        interaction("autocomplete", { commandName, options: { getFocused: () => query } })
      const price = typing(PRICE_COMMAND_NAME)
      const card = typing(CARD_COMMAND_NAME)
      await handlers.onInteraction(price.fake)
      await handlers.onInteraction(card.fake)
      const suggestions = price.respond.mock.calls[0]?.[0] ?? []
      expect(suggestions.map((item) => item.name)).toEqual([expect.stringContaining(number)])
      expect(price.respond.mock.calls).toEqual(card.respond.mock.calls)

      const editReply = mock((_: Sent) => Promise.resolve({ id: "1" }))
      const picked = interaction("command", {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: () => suggestions[0]?.value },
        deferReply: mock(() => Promise.resolve()),
        editReply,
      })
      await handlers.onInteraction(picked.fake)
      const texts = inside(sent(editReply)).map((part) => part.content ?? "")
      expect(texts.some((text) => text.includes(`${number} ·`))).toBe(true)
    }
  })

  it("says prices are not set up when the settings name no source, to those it would answer", async () => {
    // No reader is handed in, and these settings name no source of quotes.
    const off = createHandlers(settings(), data)
    const ask = (over: Record<string, unknown> = {}) =>
      interaction("command", {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: () => "BP01-030" },
        deferReply: mock(() => Promise.resolve()),
        ...over,
      })
    quiet.mockClear()
    const allowed = ask()
    await off.onInteraction(allowed.fake)
    expect<[Partial<Sent>][]>(allowed.reply.mock.calls).toEqual([
      [{ content: "查價功能尚未設定。", flags: HIDDEN }],
    ])
    expect(logged("price-off")).toHaveLength(1)
    // Anyone else learns nothing about the settings.
    const stranger = ask({
      guildId: STRANGER,
      user: { id: OTHER },
      authorizingIntegrationOwners: { 1: OTHER },
    })
    await off.onInteraction(stranger.fake)
    expect<[Partial<Sent>][]>(stranger.reply.mock.calls).toEqual([
      [{ content: "這個機器人目前不開放使用", flags: HIDDEN }],
    ])
    // A card's price button says the same.
    const pressed = interaction("button", { ...onPublic, customId: cardPriceId() })
    await off.onInteraction(pressed.fake)
    expect<[Partial<Sent>][]>(pressed.reply.mock.calls).toEqual([
      [{ content: "查價功能尚未設定。", flags: HIDDEN }],
    ])
  })

  describe("the price button under a card", () => {
    it("opens the selected printing privately and lets the presser use the preview", async () => {
      const quotes = samplePrices(data)
      const reads = mock(() => Promise.resolve(quotes))
      const handlers = createHandlers(settings(), data, undefined, reads)
      const card = interaction("command", { options: { getString: () => "BP01-002" } })
      await handlers.onInteraction(card.fake)
      const chinese = controls(sent(card.reply)).find(
        (control) => control.type === 2 && control.label === "繁中",
      )
      const translated = interaction("button", { customId: chinese?.custom_id })
      await handlers.onInteraction(translated.fake)
      const printings = controls(sent(translated.update)).find((control) => control.type === 3)
      const alternate = printings?.options.find(({ label }) => label.startsWith("BP01-002a"))
      const selected = interaction("select", {
        customId: printings?.custom_id,
        values: [alternate?.value],
      })
      await handlers.onInteraction(selected.fake)
      const price = controls(sent(selected.update)).find(
        (control) => control.type === 2 && control.label === "查看價格",
      )
      const opened = async (
        kind: "command" | "button",
        id: string,
        over: Record<string, unknown>,
      ) => {
        const editReply = mock((_: Sent) => Promise.resolve({ id }))
        const deferReply = mock((_: { flags: number }) => Promise.resolve())
        const request = interaction(kind, { deferReply, editReply, user: { id: OTHER }, ...over })
        await handlers.onInteraction(request.fake)
        expect(deferReply.mock.calls).toEqual([[{ flags: HIDDEN }]])
        return { ...request, body: sent(editReply) }
      }
      quiet.mockClear()
      const pressed = await opened("button", "10", { ...onPublic, customId: price?.custom_id })
      const command = await opened("command", "11", {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: () => "BP01-002a" },
      })
      expect(pressed.body).toEqual(command.body)
      expect(pressed.body.flags).toBe(V2)
      expect(inside(pressed.body).some((part) => part.content?.includes("BP01-002a ·"))).toBe(true)
      expect(pressed.update).not.toHaveBeenCalled()
      expect(pressed.reply).not.toHaveBeenCalled()
      expect(reads).toHaveBeenCalledTimes(2)
      const deferUpdate = mock(() => Promise.resolve())
      const editReply = mock((_: Sent) => Promise.resolve({ id: "10" }))
      const sort = interaction("button", {
        message: { ...onPrivate.message, id: "10" },
        customId: sortOf(pressed.body)?.custom_id,
        user: { id: OTHER },
        deferUpdate,
        editReply,
      })
      await handlers.onInteraction(sort.fake)
      expect(deferUpdate).toHaveBeenCalledTimes(1)
      expect(sortOf(sent(editReply))?.label).toBe("改依價格排列")
      expect(reads).toHaveBeenCalledTimes(2)
      expect(logged("price-card")[0]).toMatchObject({ user_install: 0 })
      numbersOnly(logged("price-card")[0] ?? {}, ["time", "event"])
    })
  })

  describe("the card button under a preview", () => {
    const outside = (body: Sent) =>
      outsideOf(drawn(body))?.components.flatMap((item) => (item.type === 2 ? [item.label] : []))
    const button = (body: Sent, label: string) =>
      buttonsOf(drawn(body)).find((item) => item.label === label)
    const previewOfBack = async (handlers: ReturnType<typeof priced>) => {
      const card = interaction("command", { options: { getString: () => "BP01-030" } })
      await handlers.onInteraction(card.fake)
      const flip = interaction("button", {
        customId: button(sent(card.reply), "もう一方の面")?.custom_id,
      })
      await handlers.onInteraction(flip.fake)
      const editReply = mock((_: Sent) => Promise.resolve({ id: "20" }))
      await handlers.onInteraction(
        interaction("button", {
          ...onPublic,
          customId: button(sent(flip.update), "価格を見る")?.custom_id,
          deferReply: mock(() => Promise.resolve()),
          editReply,
        }).fake,
      )
      return sent(editReply)
    }
    const viewCard = (preview: Sent) => under(preview).find((item) => item.label === "查看卡片")
    const pressCard = async (
      handlers: ReturnType<typeof priced>,
      customId: string | undefined,
      over: Record<string, unknown> = {},
    ) => {
      const deferReply = mock(() => Promise.resolve())
      const deferUpdate = mock(() => Promise.resolve())
      const editReply = mock((_: Sent) => Promise.resolve({ id: "20" }))
      const pressed = interaction("button", {
        message: { ...onPrivate.message, id: "20" },
        customId,
        deferReply,
        deferUpdate,
        editReply,
        ...over,
      })
      quiet.mockClear()
      await handlers.onInteraction(pressed.fake)
      return pressed
    }

    it("opens privately the printing and face the preview shows, as /sve-card draws them", async () => {
      const reads = mock(() => Promise.resolve(samplePrices(data)))
      const handlers = createHandlers(settings(), data, undefined, reads)
      const preview = await previewOfBack(handlers)
      expect(under(preview).map((item) => item.label)).toEqual([
        "在 svekit 看走勢",
        "查看卡片",
        "小圖",
        "隱藏操作列",
      ])
      expect(reads).toHaveBeenCalledTimes(1)
      const pressed = await pressCard(handlers, viewCard(preview)?.custom_id)
      const opened = sent(pressed.reply)
      expect(opened.flags).toBe(V2 | HIDDEN)
      expect(pressed.update).not.toHaveBeenCalled()
      expect(reads).toHaveBeenCalledTimes(1)
      // What /sve-card shows for that face of that printing, without the button that hides
      // the controls: a private reply has Discord's own dismiss.
      const back = { intId: state().intId, lang: "ja", face: 1 } as const
      const command = interaction("command", {
        options: { getString: () => encodeCustomId({ action: "show", ...back, origin: back }) },
      })
      await handlers.onInteraction(command.fake)
      const asked = sent(command.reply)
      expect(footerOf(drawn(opened))).toContain("BP01-030")
      expect(opened.components[0]).toEqual(asked.components[0])
      expect(opened.files).toEqual(asked.files)
      expect(outside(asked)).toEqual([
        "svekit で開く",
        "価格を見る",
        "画像を小さく",
        "操作バーを隠す",
      ])
      expect(outside(opened)).toEqual(["svekit で開く", "価格を見る", "画像を小さく"])
      expect(logged("price-view-card")[0]).toMatchObject({ user_install: 0 })
      numbersOnly(logged("price-view-card")[0] ?? {}, ["time", "event"])
    })

    it("opens another printing chosen in the preview and lets its private card switch back", async () => {
      const handlers = priced()
      const editReply = mock((_: Sent) => Promise.resolve({ id: "20" }))
      await handlers.onInteraction(
        interaction("command", {
          commandName: PRICE_COMMAND_NAME,
          options: { getString: () => "BP01-002" },
          deferReply: mock(() => Promise.resolve()),
          editReply,
        }).fake,
      )
      const [menu] = selectsOf(drawn(sent(editReply)))
      const alternate = menu?.options.find(({ label }) => label.startsWith("BP01-002a"))
      const chosen = interaction("select", {
        message: { ...onPrivate.message, id: "20" },
        customId: menu?.custom_id,
        values: [alternate?.value],
        deferUpdate: mock(() => Promise.resolve()),
        editReply,
      })
      await handlers.onInteraction(chosen.fake)
      const pressed = await pressCard(handlers, viewCard(sent(editReply, 1))?.custom_id)
      const opened = drawn(sent(pressed.reply))
      expect(footerOf(opened)).toContain("BP01-002a")
      const [printings] = selectsOf(opened)
      const original = printings?.options.find(({ label }) => label.startsWith("BP01-002 "))
      const switchBack = interaction("select", {
        ...onPrivate,
        customId: printings?.custom_id,
        values: [original?.value],
      })
      await handlers.onInteraction(switchBack.fake)
      expect(switchBack.reply).not.toHaveBeenCalled()
      expect(footerOf(drawn(sent(switchBack.update)))).toContain("BP01-002 ·")
      expect(outside(sent(switchBack.update))).toEqual(["在 svekit 開啟", "查看價格", "小圖"])
    })

    it("follows the card reply's rules for the site link and the price button", async () => {
      const handlers = priced()
      const preview = await previewOfBack(handlers)
      const id = viewCard(preview)?.custom_id
      // A listed user's own install: another server, a DM, a listed guild the bot is not in.
      for (const guildId of [STRANGER, null, GUILD]) {
        const pressed = await pressCard(handlers, id, {
          guildId,
          authorizingIntegrationOwners: { 1: ASKER },
        })
        expect(sent(pressed.reply).flags).toBe(V2 | HIDDEN)
        expect(outside(sent(pressed.reply))).toEqual(["画像を小さく"])
        expect(logged("price-view-card")[0]).toMatchObject({ user_install: 1 })
      }
      // Without a source of quotes the price button would only say prices are off.
      const unpriced = createHandlers(settings(), data, undefined, null)
      const pressed = await pressCard(unpriced, id)
      expect<Partial<Sent>>(sent(pressed.reply)).toEqual({
        content: "查價功能尚未設定。",
        flags: HIDDEN,
      })
      const other = await pressCard(unpriced, id, { user: { id: OTHER } })
      expect<Partial<Sent>>(sent(other.reply)).toEqual({
        content: "這個機器人目前不開放使用",
        flags: HIDDEN,
      })
    })

    it("refuses anyone the preview is not for, or who may not see prices", async () => {
      const handlers = priced()
      const id = viewCard(await previewOfBack(handlers))?.custom_id ?? ""
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      for (const [customId, over] of [
        // Someone else's preview: its controls carry who it is for.
        [id, { user: { id: OTHER } }],
        [priceControlId("card", state()), {}],
        // A user install not listed, anywhere.
        [id.replace(ASKER, OTHER), { ...theirs, guildId: STRANGER }],
        [id.replace(ASKER, OTHER), { ...theirs, guildId: null }],
        // A copy of the id on a message everyone sees.
        [id, onPublic],
      ] as const) {
        const pressed = await pressCard(handlers, customId, over)
        expect<[Partial<Sent>][]>(pressed.reply.mock.calls).toEqual([
          [{ content: "這個機器人目前不開放使用", flags: HIDDEN }],
        ])
        expect(logged("price-view-card")).toEqual([])
      }
    })

    it("keeps the card's own controls private, and its price button leads back to prices", async () => {
      const handlers = priced()
      const pressed = await pressCard(handlers, viewCard(await previewOfBack(handlers))?.custom_id)
      const opened = sent(pressed.reply)
      const english = interaction("button", {
        ...onPrivate,
        customId: button(opened, "English")?.custom_id,
      })
      await handlers.onInteraction(english.fake)
      expect(english.reply).not.toHaveBeenCalled()
      expect(outside(sent(english.update))).toEqual([
        "Open in svekit",
        "View prices",
        "Small image",
      ])
      const small = interaction("button", {
        ...onPrivate,
        customId: button(sent(english.update), "Small image")?.custom_id,
      })
      await handlers.onInteraction(small.fake)
      expect(small.reply).not.toHaveBeenCalled()
      expect(shapeOf(drawn(sent(small.update)))[0]).toBe(9)
      expect(outside(sent(small.update))).toEqual(["Open in svekit", "View prices", "Large image"])

      const priceId = button(sent(small.update), "View prices")?.custom_id ?? ""
      const editReply = mock((_: Sent) => Promise.resolve({ id: "21" }))
      const deferReply = mock((_: { flags: number }) => Promise.resolve())
      const prices = interaction("button", {
        ...onPrivate,
        locale: "en-US",
        customId: priceId,
        deferReply,
        editReply,
      })
      await handlers.onInteraction(prices.fake)
      expect(deferReply.mock.calls).toEqual([[{ flags: HIDDEN }]])
      expect(prices.update).not.toHaveBeenCalled()
      const returnId = button(sent(editReply), "View card")?.custom_id ?? ""
      const active = decodeCustomId(priceId)
      expect(active).toMatchObject({ lang: "en", face: 1 })
      expect(readPriceControl(returnId)?.state).toMatchObject({
        intId: active?.intId,
        lang: "en",
        face: 1,
      })
    })
  })

  describe("who is answered", () => {
    /** One look-up or one press of a preview's own button, and whether quotes were read. */
    const attempt = async (
      kind: "command" | "button" | "select",
      over: Record<string, unknown>,
      config = settings(),
    ) => {
      const reads = mock(() => Promise.resolve(samplePrices(data)))
      const asking = createHandlers(config, data, undefined, reads)
      const deferReply = mock((_: { flags: number }) => Promise.resolve())
      const deferUpdate = mock(() => Promise.resolve())
      const editReply = mock((_: Sent) => Promise.resolve({ id: "1" }))
      const user = (over["user"] as { id: string } | undefined)?.id ?? ASKER
      const it = interaction(kind, {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: (name: string) => (name === "query" ? "BP01-030" : null) },
        ...(kind !== "command"
          ? { ...onPrivate, customId: priceControlId("show", state(), user) }
          : {}),
        deferReply,
        deferUpdate,
        editReply,
        ...over,
      })
      quiet.mockClear()
      await asking.onInteraction(it.fake)
      return { ...it, reads, deferReply, deferUpdate, editReply }
    }
    const expectRefused = (tried: Awaited<ReturnType<typeof attempt>>) => {
      expect<[Partial<Sent>][]>(tried.reply.mock.calls).toEqual([
        [{ content: "這個機器人目前不開放使用", flags: HIDDEN }],
      ])
      // Nothing was started, and no quotes were read for someone not allowed.
      expect(tried.reads).not.toHaveBeenCalled()
      expect(tried.deferReply).not.toHaveBeenCalled()
      expect(tried.deferUpdate).not.toHaveBeenCalled()
      expect(tried.editReply).not.toHaveBeenCalled()
      expect(logged("price-denied")).toHaveLength(1)
    }
    const ownInstall = { authorizingIntegrationOwners: { 1: ASKER } }

    it("uses the price command's access rules for suggestions without reading any quotes", async () => {
      const reads = mock(() => Promise.resolve(samplePrices(data)))
      const asking = createHandlers(settings(), data, undefined, reads)
      const typing = (over: Record<string, unknown>) =>
        interaction("autocomplete", {
          commandName: PRICE_COMMAND_NAME,
          options: { getFocused: () => "BP01-030" },
          ...over,
        })
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      for (const over of [
        { ...theirs, guildId: STRANGER },
        { ...theirs, guildId: null },
        // A listed guild the bot is not installed in, through someone else's install.
        theirs,
        { guildId: STRANGER, authorizingIntegrationOwners: { 0: STRANGER } },
        { guildId: STRANGER, authorizingIntegrationOwners: { 1: OTHER } },
        { guildId: null, authorizingIntegrationOwners: { 0: "0" } },
      ]) {
        const refusedTyping = typing(over)
        await asking.onInteraction(refusedTyping.fake)
        expect(refusedTyping.respond.mock.calls).toEqual([[[]]])
        expect(refusedTyping.reply).not.toHaveBeenCalled()
      }
      // A listed user's own install anywhere, and every member of a listed guild, see them.
      for (const over of [
        ownInstall,
        { ...ownInstall, guildId: STRANGER },
        { ...ownInstall, guildId: null },
        { user: { id: OTHER } },
      ]) {
        const allowed = typing(over)
        await asking.onInteraction(allowed.fake)
        expect(allowed.respond.mock.calls[0]?.[0]).toHaveLength(1)
      }
      expect(reads).not.toHaveBeenCalled()
    })

    it("answers a listed user's own install anywhere: another server, a DM", async () => {
      for (const place of [{ guildId: STRANGER }, { guildId: null }]) {
        const tried = await attempt("command", { ...ownInstall, ...place })
        expect(tried.deferReply.mock.calls[0]?.[0].flags).toBe(HIDDEN)
        expect(sent(tried.editReply).flags).toBe(V2)
        expect(tried.reads).toHaveBeenCalledTimes(1)
        expect(logged("price-command")[0]).toMatchObject({ user_install: 1 })
      }
    })

    it("refuses a user install that is not listed, without reading any quotes", async () => {
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      expectRefused(await attempt("command", { ...theirs, guildId: STRANGER }))
      expectRefused(await attempt("command", { ...theirs, guildId: null }))
    })

    it("answers every member of a listed guild, through the guild's install", async () => {
      // Listed as a user or not: the guild is what is listed.
      for (const user of [ASKER, OTHER]) {
        const tried = await attempt("command", { user: { id: user } })
        expect(tried.deferReply.mock.calls[0]?.[0].flags).toBe(HIDDEN)
        expect(sent(tried.editReply).flags).toBe(V2)
        expect(tried.reads).toHaveBeenCalledTimes(1)
        expect(logged("price-command")[0]).toMatchObject({ user_install: 0 })
      }
    })

    it("asks for a listed user's own install in a listed guild the bot is not installed in", async () => {
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      expectRefused(await attempt("command", theirs))
      expectRefused(await attempt("button", theirs))
      const own = await attempt("command", ownInstall)
      expect(sent(own.editReply).flags).toBe(V2)
      expect(logged("price-command")[0]).toMatchObject({ user_install: 1 })
    })

    it("refuses a guild that is not listed when no listed user's install is behind it", async () => {
      expectRefused(
        await attempt("command", {
          guildId: STRANGER,
          authorizingIntegrationOwners: { 0: STRANGER },
        }),
      )
      // A listed user running someone else's install is not their own install either.
      expectRefused(
        await attempt("command", { guildId: STRANGER, authorizingIntegrationOwners: { 1: OTHER } }),
      )
    })

    it("requires the caller's own install outside a listed guild even if both users are listed", async () => {
      const both = settings(`ALLOWED_USER_IDS=${ASKER},${OTHER}\n`)
      for (const kind of ["command", "button", "select"] as const)
        expectRefused(
          await attempt(
            kind,
            { guildId: STRANGER, authorizingIntegrationOwners: { 1: OTHER } },
            both,
          ),
        )
    })

    it("keeps a listed user's quotes off public messages and previews owned by someone else", async () => {
      const publicPress = await attempt("button", { message: { flags: { has: () => false } } })
      const otherMenu = await attempt("select", {
        customId: priceControlId("print", state(), OTHER),
        values: [String(state().intId)],
      })
      for (const tried of [publicPress, otherMenu]) {
        expect(sent(tried.reply)).toMatchObject({
          content: "這個機器人目前不開放使用",
          flags: HIDDEN,
        })
        expect(tried.reads).not.toHaveBeenCalled()
        expect(tried.editReply).not.toHaveBeenCalled()
      }
    })

    it("asks the same of a card's price button, on whichever reply it sits", async () => {
      const button = { customId: cardPriceId(), ...onPublic }
      // Every member of a listed guild, and a listed user through their own install.
      for (const over of [
        { user: { id: OTHER } },
        button,
        { ...ownInstall, guildId: STRANGER },
        { ...ownInstall, guildId: null, ...onPrivate },
      ]) {
        const tried = await attempt("button", { ...button, ...over })
        expect(tried.deferReply.mock.calls[0]?.[0].flags).toBe(HIDDEN)
        expect(tried.deferUpdate).not.toHaveBeenCalled()
        expect(sent(tried.editReply).flags).toBe(V2)
        expect(tried.reads).toHaveBeenCalledTimes(1)
      }
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      // Someone pressing it on a listed user's reply in another server or a DM.
      expectRefused(
        await attempt("button", {
          ...button,
          ...ownInstall,
          user: { id: OTHER },
          guildId: STRANGER,
        }),
      )
      expectRefused(await attempt("button", { ...button, ...theirs, guildId: null }))
      expectRefused(
        await attempt("button", {
          ...button,
          guildId: STRANGER,
          authorizingIntegrationOwners: { 0: STRANGER },
        }),
      )
      // A listed guild the bot is not installed in, through someone else's install.
      expectRefused(await attempt("button", { ...button, ...theirs }))
    })

    it("asks the same of every control, whatever id it carries", async () => {
      const pressed = await attempt("button", { ...ownInstall, guildId: STRANGER })
      expect(pressed.deferUpdate).toHaveBeenCalledTimes(1)
      expect(sent(pressed.editReply).flags).toBe(V2)
      expect(logged("price-control")[0]).toMatchObject({ user_install: 1 })
      // Someone not listed, pressing a button whose id names them, or a listed user's.
      const theirs = { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } }
      expectRefused(await attempt("button", { ...theirs, guildId: STRANGER }))
      expectRefused(
        await attempt("button", {
          ...theirs,
          guildId: null,
          customId: priceControlId("show", state(), ASKER),
        }),
      )
      expectRefused(
        await attempt("button", {
          guildId: STRANGER,
          authorizingIntegrationOwners: { 0: STRANGER },
        }),
      )
      // A member of a listed guild presses the controls of their own preview.
      for (const kind of ["button", "select"] as const) {
        const member = await attempt(kind, {
          user: { id: OTHER },
          ...(kind === "select" ? { values: [String(state().intId)] } : {}),
          ...(kind === "select" ? { customId: priceControlId("print", state(), OTHER) } : {}),
        })
        expect(member.deferUpdate).toHaveBeenCalledTimes(1)
        expect(sent(member.editReply).flags).toBe(V2)
        expect(logged("price-control")[0]).toMatchObject({ user_install: 0 })
      }
    })
  })

  it("redraws the preview for a control of its own", async () => {
    const editReply = mock((_: Sent) => Promise.resolve({ id: "1" }))
    const deferUpdate = mock(() => Promise.resolve())
    const button = interaction("button", {
      ...onPrivate,
      customId: priceControlId("show", state(), ASKER),
      deferUpdate,
      editReply,
    })
    await priced().onInteraction(button.fake)
    expect(deferUpdate).toHaveBeenCalledTimes(1)
    expect(types(sent(editReply))).toEqual([17, 1])
    expect(button.reply).not.toHaveBeenCalled()
  })

  it("orders the quotes of a shown preview another way without reading them again", async () => {
    const reads = mock(() => Promise.resolve(samplePrices(data)))
    const listing = createHandlers(
      settings("PRICE_SHOP_ORDER=Sample Shop E, Sample Shop A\n"),
      data,
      undefined,
      reads,
    )
    const editReply = mock((_: Sent) => Promise.resolve({ id: "77" }))
    const command = interaction("command", {
      commandName: PRICE_COMMAND_NAME,
      options: { getString: (name: string) => (name === "query" ? "BP01-030" : null) },
      deferReply: mock(() => Promise.resolve()),
      editReply,
    })
    await listing.onInteraction(command.fake)
    expect(reads).toHaveBeenCalledTimes(1)
    const sort = sortOf(sent(editReply))
    expect(sort?.label).toBe("改依店家排列")
    /** The first text of quotes: the one after the line under the overview. */
    const firstQuotes = (body: Sent) => {
      const parts = inside(body)
      return parts[parts.findIndex((part) => part.type === 14) + 1]?.content ?? ""
    }
    expect(firstQuotes(sent(editReply))).toContain("Sample Shop B")

    quiet.mockClear()
    const press = (messageId: string) =>
      interaction("button", {
        message: { ...onPrivate.message, id: messageId },
        customId: sort?.custom_id,
        deferUpdate: mock(() => Promise.resolve()),
        editReply,
      })
    await listing.onInteraction(press("77").fake)
    expect(reads).toHaveBeenCalledTimes(1)
    expect(logged("price-control")[0]).toMatchObject({ price_kept: 1 })
    expect(logged("price-control")[0]).not.toHaveProperty("price_ms")
    // Shop by shop, in the order the settings give.
    const again = sent(editReply, 1)
    expect(firstQuotes(again)).toContain("Sample Shop E")
    expect(sortOf(again)?.label).toBe("改依價格排列")
    // The same button on a message this bot holds no quotes for reads them afresh.
    await listing.onInteraction(press("78").fake)
    expect(reads).toHaveBeenCalledTimes(2)
  })

  it("reuses the preview for five minutes after loading quotes from an already checked index", async () => {
    vi.useFakeTimers({ toFake: ["Date"] })
    try {
      const checkedAt = Date.now() - 30_000
      const timestamp = `<t:${String(Math.floor(checkedAt / 1000))}:R>`
      const reads = mock(() => Promise.resolve(samplePrices(data, checkedAt)))
      const showing = createHandlers(settings(), data, undefined, reads)
      const editReply = mock((_: Sent) => Promise.resolve({ id: "77" }))
      const command = interaction("command", {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: () => "BP01-030" },
        deferReply: () => Promise.resolve(),
        editReply,
      })
      await showing.onInteraction(command.fake)
      expect(inside(sent(editReply)).some((part) => part.content?.includes(timestamp))).toBe(true)
      const press = () =>
        showing.onInteraction(
          interaction("button", {
            message: { ...onPrivate.message, id: "77" },
            customId: sortOf(sent(editReply))?.custom_id,
            deferUpdate: () => Promise.resolve(),
            editReply,
          }).fake,
        )
      vi.advanceTimersByTime(5 * 60_000 - 1)
      await press()
      expect(reads).toHaveBeenCalledTimes(1)
      expect(inside(sent(editReply, 1)).some((part) => part.content?.includes(timestamp))).toBe(
        true,
      )
      vi.advanceTimersByTime(1)
      await press()
      expect(reads).toHaveBeenCalledTimes(2)
    } finally {
      vi.useRealTimers()
    }
  })

  it("leaves a preview up with its quotes, image and controls however long ago they were read", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] })
    try {
      const editReply = mock((_: Sent) => Promise.resolve({ id: "77" }))
      const command = interaction("command", {
        commandName: PRICE_COMMAND_NAME,
        options: { getString: () => "BP01-030" },
        deferReply: () => Promise.resolve(),
        editReply,
      })
      await priced().onInteraction(command.fake)
      await vi.advanceTimersByTimeAsync(24 * 3_600_000)
      // Nothing edits the message afterwards: no clock is set to take the quotes away.
      expect(editReply).toHaveBeenCalledTimes(1)
      expect(vi.getTimerCount()).toBe(0)
      const body = sent(editReply)
      expect(sortOf(body)).toBeDefined()
      expect(body.files).toHaveLength(1)
      expect(under(body).map((item) => item.label)).toEqual([
        "在 svekit 看走勢",
        "查看卡片",
        "小圖",
        "隱藏操作列",
      ])
    } finally {
      vi.useRealTimers()
    }
  })

  it("finishes in the newest state when an earlier edit is still in flight", async () => {
    const handlers = priced()
    const started = Promise.withResolvers<undefined>()
    const release = Promise.withResolvers<undefined>()
    const finished: string[] = []
    const press = (action: "show" | "close", editReply: () => Promise<{ id: string }>) =>
      handlers.onInteraction(
        interaction("button", {
          message: { ...onPrivate.message, id: "77" },
          customId: priceControlId(action, state(), ASKER),
          deferUpdate: () => Promise.resolve(),
          editReply,
        }).fake,
      )
    const older = press("show", async () => {
      started.resolve(undefined)
      await release.promise
      finished.push("show")
      return { id: "77" }
    })
    await started.promise
    const newer = press("close", () => {
      finished.push("close")
      return Promise.resolve({ id: "77" })
    })
    await new Promise<void>((resolve) => setImmediate(resolve))
    release.resolve(undefined)
    await Promise.all([older, newer])
    expect(finished).toEqual(["show", "close"])
  })

  it("draws the image the other size and hides the controls from the quotes it holds", async () => {
    const reads = mock(() => Promise.resolve(samplePrices(data)))
    const showing = createHandlers(settings(), data, undefined, reads)
    const editReply = mock((_: Sent) => Promise.resolve({ id: "77" }))
    const command = interaction("command", {
      commandName: PRICE_COMMAND_NAME,
      options: { getString: (name: string) => (name === "query" ? "BP01-030" : null) },
      deferReply: mock(() => Promise.resolve()),
      editReply,
    })
    await showing.onInteraction(command.fake)
    expect(under(sent(editReply)).map((item) => item.label)).toEqual([
      "在 svekit 看走勢",
      "查看卡片",
      "小圖",
      "隱藏操作列",
    ])
    expect(inside(sent(editReply))[1]?.type).toBe(12)
    const press = async (label: string, call: number) => {
      quiet.mockClear()
      const button = interaction("button", {
        message: { ...onPrivate.message, id: "77" },
        customId: under(sent(editReply, call - 1)).find((item) => item.label === label)?.custom_id,
        deferUpdate: mock(() => Promise.resolve()),
        editReply,
      })
      await showing.onInteraction(button.fake)
      expect(button.reply).not.toHaveBeenCalled()
      return sent(editReply, call)
    }
    const small = await press("小圖", 1)
    expect(inside(small)[0]?.type).toBe(9)
    expect(small.files).toHaveLength(1)
    expect(logged("price-control")[0]).toMatchObject({ price_kept: 1 })
    const bare = await press("隱藏操作列", 2)
    // The box alone, with nothing to press in it; the image and the quotes stay.
    expect(types(bare)).toEqual([17])
    expect(inside(bare).some((part) => part.type === 1)).toBe(false)
    expect(inside(bare)[0]?.type).toBe(9)
    expect(inside(bare).some((part) => part.content?.includes("Sample Shop A"))).toBe(true)
    expect(logged("price-control")[0]).toMatchObject({ price_kept: 1 })
    expect(reads).toHaveBeenCalledTimes(1)
  })

  it("asks to search again for a control this version did not write", async () => {
    const current = priceControlId("show", state(), ASKER).slice("price:p:".length)
    const card = priceControlId("card", state(), ASKER)
    for (const customId of [
      `price:live:l:${current}`,
      `price:i:${current}`,
      `price:${current}`,
      "price:live:a:v2:x",
      card.replace(":v3:", ":v2:"),
      card.slice("price:p:".length),
    ]) {
      const editReply = mock((_: Sent) => Promise.resolve({ id: "1" }))
      const button = interaction("button", { ...onPrivate, customId, editReply })
      await priced().onInteraction(button.fake)
      expect<Partial<Sent>>(sent(button.reply)).toEqual({
        content: "機器人已更新，請重新查詢",
        flags: HIDDEN,
      })
      expect(editReply).not.toHaveBeenCalled()
    }
  })

  it("rejects a select interaction carrying the card button's ID", async () => {
    const selection = interaction("select", {
      ...onPrivate,
      customId: priceControlId("card", state(), ASKER),
      values: [],
    })
    await priced().onInteraction(selection.fake)
    expect<Partial<Sent>>(sent(selection.reply)).toEqual({
      content: "機器人已更新，請重新查詢",
      flags: HIDDEN,
    })
  })
})

describe("a price look-up that fails", () => {
  // Discord's answer to a refused edit quotes what it was sent; all of this is made up.
  const PAYLOAD = "[Sample Shop A](https://shop.invalid/item/1) · **￥1,980**"
  const refused = () =>
    new DiscordAPIError(
      { code: 50035, message: `Invalid Form Body: ${PAYLOAD}` },
      50035,
      400,
      "PATCH",
      "https://discord.invalid/api/webhooks/1/made-up-interaction-token/messages/@original",
      { files: undefined, body: { components: [{ type: 10, content: PAYLOAD }] } },
    )
  const ask = (over: Record<string, unknown>) => {
    const followUp = mock((_: Sent) => Promise.resolve())
    const command = interaction("command", {
      commandName: PRICE_COMMAND_NAME,
      options: { getString: () => "BP01-030" },
      // As discord.js does, the interaction remembers that it was deferred.
      deferReply: mock(() => {
        Object.assign(command.fake, { deferred: true })
        return Promise.resolve()
      }),
      editReply: mock((_: Sent) => Promise.resolve({ id: "1" })),
      followUp,
      ...over,
    })
    return { ...command, followUp }
  }
  const failure = () => {
    const lines = quiet.mock.calls.map(([line]) => String(line))
    const line = lines.find((text) => text.includes("price-interaction-failed")) ?? ""
    for (const secret of [
      "Sample Shop",
      "1,980",
      "invalid",
      "made-up",
      "Invalid Form Body",
      GUILD,
      ASKER,
    ])
      expect(line).not.toContain(secret)
    return JSON.parse(line) as Record<string, unknown>
  }

  it("logs the stage and Discord's code when the edit is refused, and none of the payload", async () => {
    quiet.mockClear()
    const asked = ask({ editReply: mock(() => Promise.reject(refused())) })
    await createHandlers(settings(), data, undefined, () =>
      Promise.resolve(samplePrices(data)),
    ).onInteraction(asked.fake)
    expect(failure()).toMatchObject({
      stage: "edit",
      error: "DiscordAPIError",
      code: 50035,
      status: 400,
    })
    // The reader is told, privately, on the reply already deferred.
    expect<[Partial<Sent>][]>(asked.followUp.mock.calls).toEqual([
      [{ content: "讀取卡片時發生錯誤，請稍後再試", flags: HIDDEN }],
    ])
  })

  it("logs which earlier stage it was: the deferral, or reading the quotes", async () => {
    quiet.mockClear()
    const late = ask({
      deferReply: mock(() =>
        Promise.reject(
          new DiscordAPIError(
            { code: 10062, message: "Unknown interaction" },
            10062,
            404,
            "POST",
            "https://discord.invalid",
            { files: undefined, body: undefined },
          ),
        ),
      ),
    })
    await createHandlers(settings(), data, undefined, () =>
      Promise.resolve(samplePrices(data)),
    ).onInteraction(late.fake)
    expect(failure()).toMatchObject({ stage: "defer", code: 10062, status: 404 })
    // Not deferred, so the reader is answered with a reply of its own.
    expect<[Partial<Sent>][]>(late.reply.mock.calls).toEqual([
      [{ content: "讀取卡片時發生錯誤，請稍後再試", flags: HIDDEN }],
    ])

    quiet.mockClear()
    const unread = ask({})
    await createHandlers(settings(), data, undefined, () =>
      Promise.reject(new RangeError(`could not read ${PAYLOAD}`)),
    ).onInteraction(unread.fake)
    expect(failure()).toMatchObject({ stage: "price", error: "RangeError" })
  })
})

describe("the line that reports a price look-up", () => {
  it("says the same for a price look-up, with each download apart, and nothing about its content", async () => {
    const priced = createHandlers(settings(), data, undefined, (_, timing) => {
      timing("access", 1)
      timing("index", 20, 3000, "fetched")
      timing("shops", 0, undefined, "cached")
      timing("latest", 40, 50000, "fetched")
      return Promise.resolve({
        checkedAt: Date.now(),
        book: {
          index: {
            generation: 1,
            catalog_data_version: data.dataVersion,
            shops: "",
            families: {},
            shop_status: {},
          },
          shops: {},
          printings: {},
        },
      })
    })
    quiet.mockClear()
    const command = interaction("command", {
      commandName: PRICE_COMMAND_NAME,
      options: { getString: (name: string) => (name === "query" ? "BP01-030" : null) },
      deferReply: mock(() => Promise.resolve()),
      editReply: mock((_: Sent) => Promise.resolve({ id: "1" })),
    })
    await priced.onInteraction(command.fake)
    const [line] = logged("price-command")
    expect(line).toMatchObject({
      defer_ms: expect.any(Number),
      draw_ms: expect.any(Number),
      price_ms: expect.any(Number),
      price_access_ms: 1,
      price_index_ms: 20,
      price_index_bytes: 3000,
      price_index_fetched: 1,
      // A file held in memory says so, and downloads nothing.
      price_shops_ms: 0,
      price_shops_cached: 1,
      price_latest_ms: 40,
      price_latest_bytes: 50000,
      price_latest_fetched: 1,
      image_ms: expect.any(Number),
      image_bytes: expect.any(Number),
      edit_ms: expect.any(Number),
      ms: expect.any(Number),
    })
    expect(line).not.toHaveProperty("price_shops_bytes")
    numbersOnly(line ?? {}, ["event", "time"])
  })
})
