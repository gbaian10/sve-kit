import { statSync } from "node:fs"
import { afterAll, beforeAll, describe, expect, it, mock, spyOn } from "bun:test"

import type { CardData } from "../data/load"
import { samplePrices } from "../price/sample"
import {
  ASKER,
  CHANNEL,
  controls,
  drawn,
  FIXTURE_ROOT,
  GUILD,
  HIDDEN,
  interaction,
  loadFixture,
  logged as loggedBy,
  message,
  numbersOnly,
  onPrivate,
  OTHER,
  type Sent,
  sent,
  settings,
  STRANGER,
  title,
  V2,
} from "../test-utils/discord"
import { footerOf, noteOf, outsideOf, shapeOf, textsOf, topOf } from "../test-utils/layout"
import { CARD_COMMAND } from "./commands"
import { createHandlers, type Handlers, localeLang } from "./handlers"

// The decisions the adapter makes for cards: who is answered, where, and whether a control
// redraws the message or gives a private copy.

let handlers: Handlers
let limited: Handlers
let data: CardData
const quiet = spyOn(console, "log").mockImplementation(() => undefined)
const logged = (event: string) => loggedBy(quiet, event)

beforeAll(async () => {
  data = await loadFixture()
  handlers = createHandlers(settings(), data)
  limited = createHandlers(settings(`ALLOWED_CHANNEL_IDS=${CHANNEL}\n`), data)
})
afterAll(() => {
  quiet.mockRestore()
})

const closeOf = (body: Sent) =>
  controls(body).find((item) => item.custom_id?.startsWith("v3:close:"))
describe("messages", () => {
  it("answers [[…]] in an allowed guild as a reply that pings nobody, with the card image", async () => {
    const { fake, reply } = message("這張 [[BP01-030]] 怎麼樣 @everyone")
    await handlers.onMessage(fake)
    expect(reply).toHaveBeenCalledTimes(1)
    const body = sent(reply)
    expect(title(body)).toBe("試作の竜騎士")
    // A Components V2 message: a box and a row under it, and neither content nor embeds.
    expect(body.flags).toBe(V2)
    expect(body).not.toHaveProperty("content")
    expect(body).not.toHaveProperty("embeds")
    expect(topOf(drawn(body))).toEqual([17, 1])
    expect(shapeOf(drawn(body)).slice(0, 2)).toEqual([10, 12])
    expect(body.allowedMentions).toEqual({ parse: [], repliedUser: false })
    // The file itself, read from the export root.
    expect(body.files).toEqual([{ attachment: expect.any(Buffer), name: "1030.webp" }])
    expect(body.files[0]?.attachment.byteLength).toBe(
      statSync(`${FIXTURE_ROOT}/images/card_l/1030.webp`).size,
    )
    // Controls remember who asked.
    expect(controls(body)[0]?.custom_id).toBe(`v3:lang:l:1030:ja:0:1030:ja:0:${ASKER}`)
  })

  it("draws icons with the application's emojis it was given", async () => {
    const emoji = new Map([["class_dragon", "<:sve_class_dragon_0a1b2c3d:7>"]])
    const withIcons = createHandlers(settings(), data, emoji)
    const { fake, reply } = message("[[BP01-030]]")
    await withIcons.onMessage(fake)
    expect(textsOf(drawn(sent(reply)))[0]?.split("\n")[0]).toBe(
      "## <:sve_class_dragon_0a1b2c3d:7> 試作の竜騎士",
    )
  })

  it("stays silent outside the allow list, for bots, in direct messages and without [[…]]", async () => {
    const ignored = [
      message("[[BP01-030]]", { guildId: STRANGER }),
      message("[[BP01-030]]", { author: { bot: true, id: OTHER } }),
      message("[[BP01-030]]", { inGuild: () => false, guildId: null }),
      message("BP01-030 without brackets"),
    ]
    for (const { fake } of ignored) await handlers.onMessage(fake)
    expect(ignored.every(({ reply }) => reply.mock.calls.length === 0)).toBe(true)
  })

  it("keeps to the listed channels and their threads when channels are listed", async () => {
    const elsewhere = message("[[BP01-030]]", { channelId: OTHER })
    const thread = message("[[BP01-030]]", {
      channelId: OTHER,
      channel: { isThread: () => true, parentId: CHANNEL },
    })
    await limited.onMessage(elsewhere.fake)
    await limited.onMessage(thread.fake)
    expect(elsewhere.reply).not.toHaveBeenCalled()
    expect(thread.reply).toHaveBeenCalledTimes(1)
  })
})

describe("guilds", () => {
  it("leaves a guild that is not listed and stays in one that is", () => {
    const leave = mock(() => Promise.resolve())
    handlers.leaveIfUnlisted({ id: GUILD, leave })
    expect(leave).not.toHaveBeenCalled()
    handlers.leaveIfUnlisted({ id: STRANGER, leave })
    expect(leave).toHaveBeenCalledTimes(1)
  })
})

describe("/sve-card", () => {
  it("suggests cards while typing, and a picked suggestion shows exactly that printing", async () => {
    for (const [query, name] of [
      ["試作の竜", "試作の竜騎士"],
      ["試作龍", "試作龍騎士"],
      ["BP01-030", "試作の竜騎士"],
    ] as const) {
      const typing = interaction("autocomplete", {
        locale: "zh-TW",
        options: { getFocused: () => query },
      })
      await handlers.onInteraction(typing.fake)
      const suggestions = typing.respond.mock.calls[0]?.[0] ?? []
      expect(suggestions.map((item) => item.name)).toEqual([`${name} · BP01-030`])

      const picked = interaction("command", {
        locale: "zh-TW",
        options: { getString: () => suggestions[0]?.value },
      })
      await handlers.onInteraction(picked.fake)
      expect(title(sent(picked.reply))).toBe(name)
      expect(footerOf(drawn(sent(picked.reply)))).toContain("BP01-030 ·")
    }
  })

  it("lists up to 25 suggestions and none for text that matches nothing", async () => {
    const many = interaction("autocomplete", { options: { getFocused: () => "Prototype" } })
    const none = interaction("autocomplete", { options: { getFocused: () => "" } })
    await handlers.onInteraction(many.fake)
    await handlers.onInteraction(none.fake)
    const listed = many.respond.mock.calls[0]?.[0] ?? []
    expect(listed.length).toBeGreaterThan(4)
    expect(listed.length).toBeLessThanOrEqual(25)
    expect(none.respond.mock.calls[0]?.[0]).toEqual([])
  })

  it("answers typed text by the query rules: a JP card number in Japanese, the rest in the user's Discord language", async () => {
    for (const locale of ["ja", "zh-TW", "en-US"]) {
      const typed = interaction("command", { locale, options: { getString: () => "BP01-030" } })
      await handlers.onInteraction(typed.fake)
      expect(title(sent(typed.reply))).toBe("試作の竜騎士")
      // Shown to everyone, like the answer to [[…]], with the large image.
      expect(sent(typed.reply).flags).toBe(V2)
      expect(shapeOf(drawn(sent(typed.reply))).slice(0, 2)).toEqual([10, 12])
    }
    const missing = interaction("command", {
      locale: "en-US",
      options: { getString: () => "zzzzzz" },
    })
    await handlers.onInteraction(missing.fake)
    expect(noteOf(drawn(sent(missing.reply)))).toBe('No card found for "zzzzzz"')
    expect(localeLang("zh-TW")).toBe("zh-Hant")
    expect(localeLang("en-GB")).toBe("en")
  })

  it("asks for the query alone, wherever the app is installed, and no other command name is answered", async () => {
    // The query is all it asks: language and image size are buttons on the answer.
    expect(CARD_COMMAND.options.map((option) => option.name)).toEqual(["query"])
    // Guild and user installs; guilds, the bot's DM, other DMs and group DMs.
    expect(CARD_COMMAND).toMatchObject({ integration_types: [0, 1], contexts: [0, 1, 2] })
    for (const kind of ["command", "autocomplete"] as const) {
      const old = interaction(kind, {
        commandName: "card",
        options: { getString: () => "BP01-030", getFocused: () => "BP01-030" },
      })
      await handlers.onInteraction(old.fake)
      expect(old.reply).not.toHaveBeenCalled()
      expect(old.respond).not.toHaveBeenCalled()
    }
  })
})

describe("the line that reports a handled event", () => {
  it("says where the time of a card look-up went: drawing, reading the image, sending", async () => {
    quiet.mockClear()
    const { fake } = message("[[BP01-030]]")
    await handlers.onMessage(fake)
    const [line] = logged("message")
    expect(Object.keys(line ?? {}).sort()).toEqual(
      ["draw_ms", "event", "image_bytes", "image_ms", "ms", "replies", "reply_ms", "time"].sort(),
    )
    expect(line?.["image_bytes"]).toBe(statSync(`${FIXTURE_ROOT}/images/card_l/1030.webp`).size)
    numbersOnly(line ?? {}, ["event", "time"])

    quiet.mockClear()
    const command = interaction("command", { options: { getString: () => "BP01-030" } })
    await handlers.onInteraction(command.fake)
    expect(logged("command")[0]).toMatchObject({
      draw_ms: expect.any(Number),
      image_ms: expect.any(Number),
      reply_ms: expect.any(Number),
      ms: expect.any(Number),
    })
  })
})

describe("who sees the answer to /sve-card", () => {
  const typed = { options: { getString: () => "BP01-030" } }
  const flagsOf = async (over: Record<string, unknown>) => {
    const command = interaction("command", { ...typed, ...over })
    await handlers.onInteraction(command.fake)
    return sent(command.reply).flags
  }

  it("is everyone through the guild's install, also when they installed it too", async () => {
    expect(await flagsOf({ authorizingIntegrationOwners: { 0: GUILD } })).toBe(V2)
    expect(await flagsOf({ authorizingIntegrationOwners: { 0: GUILD, 1: ASKER } })).toBe(V2)
  })

  it("is everyone through a user install only: other servers, DMs", async () => {
    const mine = { authorizingIntegrationOwners: { 1: ASKER } }
    expect(await flagsOf({ ...mine, guildId: STRANGER })).toBe(V2)
    expect(await flagsOf({ ...mine, guildId: null })).toBe(V2)
    // The bot's own DM lists the app under key 0 without a guild; that is not a guild install.
    expect(
      await flagsOf({ authorizingIntegrationOwners: { 0: "0", 1: ASKER }, guildId: null }),
    ).toBe(V2)
  })

  it("keeps a private copy private when its controls redraw it", async () => {
    const press = interaction("button", {
      ...onPrivate,
      customId: `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}`,
    })
    await handlers.onInteraction(press.fake)
    // An update edits the message in place, so it never becomes a new public one.
    expect(press.update).toHaveBeenCalledOnce()
    expect(press.reply).not.toHaveBeenCalled()
  })
})

describe("the button that takes the controls off a reply", () => {
  const typed = { options: { getString: () => "BP01-030" } }
  const closeId = `v3:close:l:1030:ja:0:1030:ja:0:${ASKER}`

  it("is last in the row under the box of a reply everyone sees", async () => {
    const { fake, reply } = message("[[BP01-030]]")
    await handlers.onMessage(fake)
    expect(outsideOf(drawn(sent(reply)))?.components).toMatchObject([
      { label: "svekit で開く" },
      { label: "画像を小さく", custom_id: `v3:image:s:1030:ja:0:1030:ja:0:${ASKER}` },
      { label: "操作バーを隠す", custom_id: closeId },
    ])
    // The command answers in public through either install.
    const installs = [{}, { authorizingIntegrationOwners: { 1: ASKER }, guildId: null }]
    for (const install of installs) {
      const open = interaction("command", { ...typed, ...install })
      await handlers.onInteraction(open.fake)
      expect(closeOf(sent(open.reply))?.custom_id).toBe(closeId)
    }
  })

  it("is left out when a private copy is redrawn, which Discord lets its reader dismiss", async () => {
    const redraw = interaction("button", {
      ...onPrivate,
      customId: `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}`,
    })
    await handlers.onInteraction(redraw.fake)
    expect(closeOf(sent(redraw.update))).toBeUndefined()
  })

  it("stays on a public reply the asker redraws, and off the private copy of anyone else", async () => {
    const customId = `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}`
    const own = interaction("button", { customId })
    await handlers.onInteraction(own.fake)
    expect(closeOf(sent(own.update))?.custom_id).toBe(`v3:close:l:5030:en:0:1030:zh:0:${ASKER}`)
    const guest = interaction("button", { customId, user: { id: OTHER } })
    await handlers.onInteraction(guest.fake)
    expect(sent(guest.reply).flags).toBe(V2 | HIDDEN)
    expect(closeOf(sent(guest.reply))).toBeUndefined()
  })

  it("removes every control for the asker and leaves the card as it is", async () => {
    const press = interaction("button", { customId: closeId })
    await handlers.onInteraction(press.fake)
    // The card is components as well, so it is drawn again without the rows, image included.
    const body = sent(press.update)
    expect(title(body)).toBe("試作の竜騎士")
    // The box alone: the row under it goes too.
    expect(topOf(drawn(body))).toEqual([17])
    expect(controls(body)).toEqual([])
    expect(shapeOf(drawn(body)).slice(0, 2)).toEqual([10, 12])
    expect(shapeOf(drawn(body))).not.toContain(1)
    expect(body.files[0]?.name).toBe("1030.webp")
    expect(body.flags).toBe(V2)
    expect(press.reply).not.toHaveBeenCalled()
  })

  it("leaves the message alone when the card is gone from the data, and says so privately", async () => {
    const press = interaction("button", {
      customId: `v3:close:l:999999:zh:0:999999:zh:0:${ASKER}`,
    })
    await handlers.onInteraction(press.fake)
    expect(press.update).not.toHaveBeenCalled()
    expect<Partial<Sent>>(sent(press.reply)).toEqual({
      content: "卡片資料已更新，請重新查詢",
      flags: 64,
    })
  })

  it("tells anyone else privately that only the asker can, and changes nothing", async () => {
    const press = interaction("button", { customId: closeId, user: { id: OTHER }, locale: "ja" })
    await handlers.onInteraction(press.fake)
    expect(press.update).not.toHaveBeenCalled()
    expect<Partial<Sent>>(sent(press.reply)).toEqual({
      content: "操作バーを隠せるのは検索した人だけです",
      flags: 64,
    })
  })
})

describe("a user install, outside the listed guilds", () => {
  const mine = { authorizingIntegrationOwners: { 1: ASKER } }
  const typed = { options: { getString: () => "BP01-030", getFocused: () => "BP01-030" } }

  it("answers a listed user publicly in a DM and in a server the bot is not in", async () => {
    for (const guildId of [null, STRANGER]) {
      const command = interaction("command", { ...mine, ...typed, guildId })
      await handlers.onInteraction(command.fake)
      const body = sent(command.reply)
      expect(title(body)).toBe("試作の竜騎士")
      expect(body.flags).toBe(V2)
      expect(body.files[0]?.name).toBe("1030.webp")
      const typing = interaction("autocomplete", { ...mine, ...typed, guildId })
      await handlers.onInteraction(typing.fake)
      expect(typing.respond.mock.calls[0]?.[0]).toHaveLength(1)
    }
  })

  it("tells anyone else privately that the bot is not open, and suggests nothing", async () => {
    const strangers = [
      { authorizingIntegrationOwners: { 1: OTHER }, user: { id: OTHER } },
      // Added to an unlisted server by its guild install only.
      { authorizingIntegrationOwners: { 0: STRANGER } },
    ]
    for (const over of strangers) {
      const command = interaction("command", { ...typed, guildId: STRANGER, ...over })
      await handlers.onInteraction(command.fake)
      expect<Partial<Sent>>(sent(command.reply)).toEqual({
        content: "這個機器人目前不開放使用",
        flags: 64,
      })
      const typing = interaction("autocomplete", { ...typed, guildId: STRANGER, ...over })
      await handlers.onInteraction(typing.fake)
      expect(typing.respond.mock.calls[0]?.[0]).toEqual([])
    }
  })

  it("lets the asker redraw the answer and gives anyone else a private copy", async () => {
    const customId = `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}`
    const own = interaction("button", { ...mine, guildId: null, customId })
    await handlers.onInteraction(own.fake)
    expect(title(sent(own.update))).toBe("Prototype Dragoon")
    expect(sent(own.update).files[0]?.name).toBe("5030.webp")

    const guest = interaction("button", {
      ...mine,
      guildId: STRANGER,
      customId,
      user: { id: OTHER },
    })
    await handlers.onInteraction(guest.fake)
    expect(guest.update).not.toHaveBeenCalled()
    expect(sent(guest.reply).flags).toBe(V2 | HIDDEN)
    expect(title(sent(guest.reply))).toBe("Prototype Dragoon")
  })

  it("refuses a control on an answer that an unlisted install produced", async () => {
    const press = interaction("button", {
      authorizingIntegrationOwners: { 1: OTHER },
      guildId: STRANGER,
      customId: `v3:lang:l:5030:en:0:1030:zh:0:${OTHER}`,
      user: { id: OTHER },
    })
    await handlers.onInteraction(press.fake)
    expect(press.update).not.toHaveBeenCalled()
    expect(sent(press.reply).content).toBe("這個機器人目前不開放使用")
  })

  it("still does not answer [[…]] there: messages are for listed guilds only", async () => {
    const { fake, reply } = message("[[BP01-030]]", { guildId: STRANGER })
    await handlers.onMessage(fake)
    expect(reply).not.toHaveBeenCalled()
  })
})

describe("the site link and the price button, by where the reply is", () => {
  const typed = (query: string) => ({ options: { getString: () => query } })
  const priced = () =>
    createHandlers(settings(), data, undefined, () => Promise.resolve(samplePrices(data)))
  const outside = (body: Sent) =>
    outsideOf(drawn(body))?.components.map((item) => (item as { label: string }).label)
  const mine = { authorizingIntegrationOwners: { 1: ASKER } }

  it("are under a card answered in a listed guild, the price button only with a source of quotes", async () => {
    const asking = priced()
    const { fake, reply } = message("[[BP01-030]]")
    await asking.onMessage(fake)
    const both = ["svekit で開く", "価格を見る", "画像を小さく", "操作バーを隠す"]
    expect(outside(sent(reply))).toEqual(both)
    for (const install of [{ 0: GUILD }, { 0: GUILD, 1: ASKER }]) {
      const command = interaction("command", {
        ...typed("BP01-030"),
        authorizingIntegrationOwners: install,
      })
      await asking.onInteraction(command.fake)
      expect(outside(sent(command.reply))).toEqual(both)
    }
    const unpriced = interaction("command", typed("BP01-030"))
    await handlers.onInteraction(unpriced.fake)
    expect(outside(sent(unpriced.reply))).toEqual([
      "svekit で開く",
      "画像を小さく",
      "操作バーを隠す",
    ])
  })

  it("stay off a card answered through a user install, however it is redrawn", async () => {
    const asking = priced()
    // Another server, a DM, and a listed guild the bot is not installed in.
    for (const guildId of [null, STRANGER, GUILD]) {
      const command = interaction("command", { ...mine, ...typed("BP01-030"), guildId })
      await asking.onInteraction(command.fake)
      const body = sent(command.reply)
      expect(outside(body)).toEqual(["画像を小さく", "操作バーを隠す"])
      // Each control of the reply draws it the same: the asker's redraw, a copy for anyone
      // else, the other image size.
      const english = controls(body).find((item) => "label" in item && item.label === "English")
      const shrink = controls(body).find((item) => "label" in item && item.label === "画像を小さく")
      const own = interaction("button", { ...mine, guildId, customId: english?.custom_id })
      await asking.onInteraction(own.fake)
      expect(title(sent(own.update))).toBe("Prototype Dragoon")
      expect(outside(sent(own.update))).toEqual(["Small image", "Hide controls"])
      const guest = interaction("button", {
        ...mine,
        guildId,
        customId: english?.custom_id,
        user: { id: OTHER },
      })
      await asking.onInteraction(guest.fake)
      expect(sent(guest.reply).flags).toBe(V2 | HIDDEN)
      expect(outside(sent(guest.reply))).toEqual(["Small image"])
      const small = interaction("button", { ...mine, guildId, customId: shrink?.custom_id })
      await asking.onInteraction(small.fake)
      expect(outside(sent(small.update))).toEqual(["画像を大きく", "操作バーを隠す"])
      const multiple = interaction("command", { ...mine, ...typed("BP01-002"), guildId })
      await asking.onInteraction(multiple.fake)
      const printings = controls(sent(multiple.reply)).find((item) => item.type === 3)
      const alternate = printings?.options.find(({ label }) => label.startsWith("BP01-002a"))
      const menu = interaction("select", {
        ...mine,
        guildId,
        customId: printings?.custom_id,
        values: [alternate?.value],
      })
      await asking.onInteraction(menu.fake)
      const selected = sent(menu.update)
      expect(footerOf(drawn(selected))).toContain("BP01-002a")
      expect(outside(selected)).toEqual(["画像を小さく", "操作バーを隠す"])
    }
  })

  it("leave the list of candidates without the link to the site through a user install", async () => {
    const link = (body: Sent) => controls(body).some((item) => "url" in item)
    const here = interaction("command", typed("BP01-0"))
    await handlers.onInteraction(here.fake)
    expect(link(sent(here.reply))).toBe(true)
    const elsewhere = interaction("command", { ...mine, ...typed("BP01-0"), guildId: null })
    await handlers.onInteraction(elsewhere.fake)
    expect(link(sent(elsewhere.reply))).toBe(false)
    const language = controls(sent(elsewhere.reply)).find(
      (item) => "label" in item && item.label === "English",
    )
    const read = interaction("button", { ...mine, guildId: null, customId: language?.custom_id })
    await handlers.onInteraction(read.fake)
    expect(link(sent(read.update))).toBe(false)
  })
})

describe("buttons and selects", () => {
  it("redraws the message for whoever asked, replacing its components and attachments", async () => {
    const press = interaction("button", { customId: `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}` })
    await handlers.onInteraction(press.fake)
    expect(press.reply).not.toHaveBeenCalled()
    const body = sent(press.update)
    expect(title(body)).toBe("Prototype Dragoon")
    expect(body.flags).toBe(V2)
    // A Components V2 message has neither, and an edit must not name them.
    expect(body).not.toHaveProperty("content")
    expect(body).not.toHaveProperty("embeds")
    expect(body.attachments).toEqual([])
    expect(body.files[0]?.name).toBe("5030.webp")
  })

  describe("the image of a message that is redrawn", () => {
    // The message shows the JP printing's image, as Discord lists it on the message.
    const holding = {
      message: {
        flags: { has: (flag: number) => flag === V2 },
        components: [],
        attachments: [{ id: "777777777777777777", name: "1030.webp" }],
      },
    }

    it("is kept by its id, not uploaded again, when the control leaves it as it is", async () => {
      for (const customId of [
        // Another language of the same printing, the other image size, hiding the controls.
        `v3:lang:l:1030:zh:0:1030:ja:0:${ASKER}`,
        `v3:image:s:1030:ja:0:1030:ja:0:${ASKER}`,
        `v3:close:l:1030:ja:0:1030:ja:0:${ASKER}`,
      ]) {
        quiet.mockClear()
        const press = interaction("button", { ...holding, customId })
        await handlers.onInteraction(press.fake)
        expect(press.update).toHaveBeenCalledOnce()
        const body = sent(press.update)
        expect(body.files).toEqual([])
        expect(body.attachments).toEqual([{ id: "777777777777777777" }])
        // The components still point at the file by its name.
        expect(JSON.stringify(body.components)).toContain("attachment://1030.webp")
        const [line] = logged("control")
        expect(line).toMatchObject({ image_kept: 1, update_ms: expect.any(Number) })
        expect(line).not.toHaveProperty("image_bytes")
      }
    })

    it("is replaced by an upload when the control shows another printing", async () => {
      quiet.mockClear()
      const press = interaction("button", {
        ...holding,
        customId: `v3:lang:l:5030:en:0:1030:ja:0:${ASKER}`,
      })
      await handlers.onInteraction(press.fake)
      const body = sent(press.update)
      expect(body.attachments).toEqual([])
      expect(body.files).toEqual([{ attachment: expect.any(Buffer), name: "5030.webp" }])
      const [line] = logged("control")
      expect(line).toMatchObject({ image_bytes: body.files[0]?.attachment.byteLength })
      expect(line).not.toHaveProperty("image_kept")
    })

    it("is uploaded after all when Discord does not take the kept file", async () => {
      quiet.mockClear()
      const update = mock((_: Sent) => Promise.resolve()).mockRejectedValueOnce(
        new Error("Invalid Form Body"),
      )
      const press = interaction("button", {
        ...holding,
        customId: `v3:lang:l:1030:zh:0:1030:ja:0:${ASKER}`,
        update,
      })
      await handlers.onInteraction(press.fake)
      expect(update).toHaveBeenCalledTimes(2)
      expect(sent(update, 1).attachments).toEqual([])
      expect(sent(update, 1).files[0]?.name).toBe("1030.webp")
      expect(logged("image-keep-failed")).toHaveLength(1)
      expect(logged("control")[0]).not.toHaveProperty("image_kept")
    })
  })

  it("draws the image the size its control carries: the button changes it, the others keep it", async () => {
    const public_ = {
      message: { flags: { has: (flag: number) => flag === V2 }, components: [], attachments: [] },
    }
    // The button under a large image asks for the small one, beside the name.
    const shrink = interaction("button", {
      ...public_,
      customId: `v3:image:s:1030:ja:0:1030:ja:0:${ASKER}`,
    })
    await handlers.onInteraction(shrink.fake)
    const small = sent(shrink.update)
    expect(shapeOf(drawn(small))[0]).toBe(9)
    expect(title(small)).toBe("試作の竜騎士")
    expect(outsideOf(drawn(small))?.components).toMatchObject([
      { label: "svekit で開く" },
      { label: "画像を大きく", custom_id: `v3:image:l:1030:ja:0:1030:ja:0:${ASKER}` },
      { label: "操作バーを隠す", custom_id: `v3:close:s:1030:ja:0:1030:ja:0:${ASKER}` },
    ])
    // Every other control of the small card carries "small" on.
    const english = controls(small).find((item) => "label" in item && item.label === "English")
    expect(english?.custom_id).toBe(`v3:lang:s:5030:en:0:1030:ja:0:${ASKER}`)
    const press = interaction("button", { ...public_, customId: english?.custom_id })
    await handlers.onInteraction(press.fake)
    expect(shapeOf(drawn(sent(press.update)))[0]).toBe(9)
    expect(title(sent(press.update))).toBe("Prototype Dragoon")
    // A copy for someone else is drawn the same way, and its own button changes it back.
    const guest = interaction("button", {
      ...public_,
      customId: english?.custom_id,
      user: { id: OTHER },
    })
    await handlers.onInteraction(guest.fake)
    const copy = sent(guest.reply)
    expect(copy.flags).toBe(V2 | HIDDEN)
    expect(shapeOf(drawn(copy))[0]).toBe(9)
    expect(outsideOf(drawn(copy))?.components).toMatchObject([
      { label: "Open in svekit" },
      { label: "Large image", custom_id: `v3:image:l:5030:en:0:1030:ja:0:${OTHER}` },
    ])
    // Hiding the controls leaves the card as small as it is shown.
    const hide = interaction("button", {
      ...public_,
      customId: `v3:close:s:1030:ja:0:1030:ja:0:${ASKER}`,
    })
    await handlers.onInteraction(hide.fake)
    expect(topOf(drawn(sent(hide.update)))).toEqual([17])
    expect(shapeOf(drawn(sent(hide.update)))[0]).toBe(9)
  })

  it("gives anyone else a private copy whose controls are their own", async () => {
    const press = interaction("button", {
      customId: `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}`,
      user: { id: OTHER },
    })
    await handlers.onInteraction(press.fake)
    expect(press.update).not.toHaveBeenCalled()
    const body = sent(press.reply)
    expect(body.flags).toBe(V2 | HIDDEN)
    expect(title(body)).toBe("Prototype Dragoon")
    expect(controls(body)[0]?.custom_id).toBe(`v3:lang:l:1030:ja:0:1030:zh:0:${OTHER}`)
  })

  it("shows the printing a select chose", async () => {
    const choose = interaction("select", {
      customId: `v3:print:l:1002:zh:0:1002:zh:0:${ASKER}`,
      values: ["1102"],
    })
    await handlers.onInteraction(choose.fake)
    const menu = controls(sent(choose.update)).find((item) => item.type === 3)
    expect(menu?.custom_id).toBe(`v3:print:l:1102:zh:0:1002:zh:0:${ASKER}`)
  })

  it("resets the message to what it first showed", async () => {
    const press = interaction("button", { customId: `v3:reset:l:1030:zh:0:1030:zh:0:${ASKER}` })
    await handlers.onInteraction(press.fake)
    const body = sent(press.update)
    expect(title(body)).toBe("試作龍騎士")
    const resetOf = (sentBody: Sent) =>
      controls(sentBody).find((item) => item.custom_id?.startsWith("v3:reset:l:"))
    // Back where it started there is nothing to reset to, so the button is gone.
    expect(resetOf(body)).toBeUndefined()
    // Another language is still where it started: no button either.
    const english = interaction("button", { customId: `v3:lang:l:5030:en:0:1030:zh:0:${ASKER}` })
    await handlers.onInteraction(english.fake)
    expect(resetOf(sent(english.update))).toBeUndefined()
    // Away from the first state it is there and points back to it.
    const away = interaction("button", { customId: `v3:face:l:5030:en:1:1030:zh:0:${ASKER}` })
    await handlers.onInteraction(away.fake)
    expect(resetOf(sent(away.update))).toMatchObject({
      label: "↺ Reset",
      custom_id: `v3:reset:l:1030:zh:0:1030:zh:0:${ASKER}`,
    })
  })

  it("reads a list of card numbers in another language, on the message for its asker", async () => {
    const { fake, reply } = message("[[BP01-00]]")
    await handlers.onMessage(fake)
    const list = sent(reply)
    expect(list.flags).toBe(V2)
    const chinese = controls(list).find((item) => item.type === 2 && item.label === "繁中")
    expect(chinese?.custom_id).toBe(`v3:list:zh:zh:${ASKER}:BP01-00`)
    const labels = (body: Sent) =>
      controls(body).flatMap((item) => (item.type === 2 && item.style === 2 ? [item.label] : []))

    quiet.mockClear()
    const press = interaction("button", { customId: chinese?.custom_id })
    await handlers.onInteraction(press.fake)
    const redrawn = sent(press.update)
    expect(press.reply).not.toHaveBeenCalled()
    expect(labels(redrawn).slice(0, 4)).not.toEqual(labels(list).slice(0, 4))
    expect(controls(redrawn).find((item) => item.type === 2 && item.style === 1)).toMatchObject({
      label: "繁中",
    })
    expect(logged("control")[0]).toMatchObject({ update_ms: expect.any(Number) })
    // Someone else reads it in a copy of their own, whose buttons are theirs.
    const other = interaction("button", { customId: chinese?.custom_id, user: { id: OTHER } })
    await handlers.onInteraction(other.fake)
    expect(other.update).not.toHaveBeenCalled()
    const copy = sent(other.reply)
    expect(copy.flags).toBe(V2 | HIDDEN)
    expect(
      controls(copy).every(
        (item) => item.type !== 2 || item.url !== undefined || item.custom_id?.includes(OTHER),
      ),
    ).toBe(true)
    // A stranger's install gets the usual refusal: a list control is checked as any other.
    const refused = interaction("button", {
      customId: chinese?.custom_id,
      guildId: STRANGER,
      authorizingIntegrationOwners: { 0: STRANGER },
    })
    await handlers.onInteraction(refused.fake)
    expect(refused.reply.mock.calls[0]?.[0]).toMatchObject({ content: "這個機器人目前不開放使用" })
    expect(refused.update).not.toHaveBeenCalled()
  })

  it("switches to a card the text mentions, from a button or a select, keeping the way back", async () => {
    const button = interaction("button", { customId: `v3:ref:l:1081:zh:0:1030:zh:0:${ASKER}` })
    await handlers.onInteraction(button.fake)
    const shown = sent(button.update)
    expect(shown.files[0]?.name).toBe("1081.webp")
    expect(controls(shown)[0]?.custom_id).toContain(`:1030:zh:0:${ASKER}`)
    const menu = interaction("select", {
      customId: `v3:ref:l:1030:zh:1:1030:zh:0:${ASKER}`,
      values: ["1081:0"],
    })
    await handlers.onInteraction(menu.fake)
    expect(sent(menu.update).files[0]?.name).toBe("1081.webp")
    // Someone else who presses it gets their own copy, as with every control.
    const other = interaction("button", {
      customId: `v3:ref:l:1081:zh:0:1030:zh:0:${ASKER}`,
      user: { id: OTHER },
    })
    await handlers.onInteraction(other.fake)
    expect(sent(other.reply).flags).toBe(V2 | HIDDEN)
    expect(other.update).not.toHaveBeenCalled()
  })

  it("answers a control it cannot read privately instead of failing", async () => {
    // Anything else, and a control of a message from before the image size was part of the id.
    for (const customId of ["something-else", `v2:lang:5030:en:0:1030:zh:0:${ASKER}`]) {
      const press = interaction("button", { customId })
      await handlers.onInteraction(press.fake)
      expect(press.update).not.toHaveBeenCalled()
      expect<Partial<Sent>>(sent(press.reply)).toEqual({
        content: "機器人已更新，請重新查詢",
        flags: 64,
      })
    }
  })

  it("says the card data changed when a control it can read names a card that is gone", async () => {
    const press = interaction("button", {
      customId: `v3:lang:l:999999:zh:0:999999:zh:0:${ASKER}`,
    })
    await handlers.onInteraction(press.fake)
    expect(noteOf(drawn(sent(press.update)))).toBe("卡片資料已更新，請重新查詢")
  })
})
