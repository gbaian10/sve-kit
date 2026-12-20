import { describe, expect, it } from "bun:test"

import {
  type CardState,
  type ControlState,
  decodeCustomId,
  decodeListId,
  encodeCustomId,
  encodeListId,
  mentionValue,
  selectedState,
} from "./custom-id"

const ORIGIN: CardState = { intId: 60593, lang: "zh-Hant", face: 0 }

describe("custom_id", () => {
  it("round-trips every action, language, face and image size, with or without the asking user", () => {
    const states = [
      { action: "show", ...ORIGIN, imageSize: "large", origin: ORIGIN },
      {
        action: "lang",
        intId: 20803,
        lang: "ja",
        face: 0,
        imageSize: "small",
        origin: ORIGIN,
        userId: "123456789012345678",
      },
      {
        action: "face",
        intId: 1030,
        lang: "en",
        face: 1,
        imageSize: "large",
        origin: { intId: 1030, lang: "en", face: 0 },
      },
      {
        action: "evolve",
        intId: 20804,
        lang: "zh-Hant",
        face: 0,
        imageSize: "small",
        origin: ORIGIN,
        userId: "98765432109876543",
      },
      {
        action: "print",
        intId: 9007199254740991,
        lang: "ja",
        face: 9,
        imageSize: "large",
        origin: ORIGIN,
      },
      { action: "ref", intId: 20264, lang: "zh-Hant", face: 0, imageSize: "large", origin: ORIGIN },
      {
        action: "reset",
        ...ORIGIN,
        imageSize: "small",
        origin: ORIGIN,
        userId: "123456789012345678",
      },
      { action: "image", ...ORIGIN, imageSize: "small", origin: ORIGIN },
      { action: "close", ...ORIGIN, imageSize: "large", origin: ORIGIN },
      {
        action: "price",
        intId: 1030,
        lang: "ja",
        face: 0,
        imageSize: "small",
        origin: ORIGIN,
        userId: "123456789012345678",
      },
      { action: "card", ...ORIGIN, imageSize: "large", origin: ORIGIN },
      {
        action: "price",
        intId: 1030,
        lang: "ja",
        face: 0,
        imageSize: "small",
        origin: ORIGIN,
        userId: "123456789012345678",
      },
    ] as const satisfies readonly ControlState[]
    for (const state of states) expect(decodeCustomId(encodeCustomId(state))).toEqual(state)
    expect(encodeCustomId(states[0])).toBe("v3:show:l:60593:zh:0:60593:zh:0")
    expect(encodeCustomId(states[1])).toBe("v3:lang:s:20803:ja:0:60593:zh:0:123456789012345678")
    const last = states.at(-1)
    if (!last) throw new Error("missing control state")
    expect(encodeCustomId(last)).toBe("v3:price:s:1030:ja:0:60593:zh:0:123456789012345678")
    // A control that does not say draws the image large.
    expect(encodeCustomId({ action: "show", ...ORIGIN, origin: ORIGIN })).toBe(
      "v3:show:l:60593:zh:0:60593:zh:0",
    )
  })

  it("stays within Discord's 100 characters for the longest state it can write", () => {
    const longest: CardState = { intId: 9007199254740991, lang: "zh-Hant", face: 9 }
    const id = encodeCustomId({
      action: "evolve",
      ...longest,
      origin: longest,
      userId: "12345678901234567890",
    })
    expect(id).toHaveLength(76)
  })

  it("refuses to write a state it could not read back", () => {
    const state: ControlState = { action: "show", intId: 1, lang: "ja", face: 0, origin: ORIGIN }
    expect(() => encodeCustomId({ ...state, intId: 0 })).toThrow(RangeError)
    expect(() => encodeCustomId({ ...state, intId: 1.5 })).toThrow(RangeError)
    expect(() => encodeCustomId({ ...state, face: 10 })).toThrow(RangeError)
    expect(() => encodeCustomId({ ...state, origin: { ...ORIGIN, intId: 0 } })).toThrow(RangeError)
    expect(() => encodeCustomId({ ...state, userId: "someone" })).toThrow(RangeError)
  })

  it("reads anything it did not write as null", () => {
    for (const id of [
      "",
      "v3:show:l:9007199254740993:ja:0:1:ja:0",
      // The formats before the origin and before the image size were added.
      "v1:show:1:ja:0",
      "v1:show:1:ja:0:123456789012345678",
      "v2:show:1:ja:0:1:ja:0",
      "v3:show:1:ja:0:1:ja:0",
      "v3:show:l:1:ja:0",
      "v3:open:l:1:ja:0:1:ja:0",
      "v3:show:x:1:ja:0:1:ja:0",
      "v3:show:l:0:ja:0:1:ja:0",
      "v3:show:l:01:ja:0:1:ja:0",
      "v3:show:l:1e3:ja:0:1:ja:0",
      "v3:show:l:1:zh-Hant:0:1:ja:0",
      "v3:show:l:1:ja:10:1:ja:0",
      "v3:show:l:1:ja:0:0:ja:0",
      "v3:show:l:1:ja:0:1:xx:0",
      "v3:show:l:1:ja:0:1:ja",
      "v3:show:l:1:ja:0:1:ja:0:abc",
      "v3:show:l:1:ja:0:1:ja:0:123456789012345678:extra",
    ])
      expect(decodeCustomId(id)).toBeNull()
  })

  it("takes the printing a select chose from its option value, keeping face, image size and origin", () => {
    expect(selectedState("v3:print:l:1002:zh:1:1002:ja:0:123456789012345678", "1102")).toEqual({
      action: "print",
      intId: 1102,
      lang: "zh-Hant",
      face: 1,
      imageSize: "large",
      origin: { intId: 1002, lang: "ja", face: 0 },
      userId: "123456789012345678",
    })
    expect(selectedState("v3:print:s:1002:zh:0:1002:zh:0", "1102")?.imageSize).toBe("small")
    expect(selectedState("v3:print:l:1002:zh:0:1002:zh:0", undefined)).toBeNull()
    expect(selectedState("v3:print:l:1002:zh:0:1002:zh:0", "abc")).toBeNull()
    expect(selectedState("v3:print:l:1002:zh:0:1002:zh:0", "9007199254740993")).toBeNull()
    expect(selectedState("nonsense", "1102")).toBeNull()
  })

  it("opens a mentioned card a select chose at the face the text names", () => {
    const front = { intId: 1081, lang: "zh-Hant", face: 0 } as const
    expect(mentionValue(front)).toBe("1081:0")
    expect(selectedState("v3:ref:l:1030:zh:1:1030:zh:0", mentionValue(front))).toMatchObject({
      action: "ref",
      intId: 1081,
      face: 0,
      origin: { intId: 1030, lang: "zh-Hant", face: 0 },
    })
    expect(selectedState("v3:ref:l:1030:zh:0:1030:zh:0", "1081:1")).toMatchObject({
      intId: 1081,
      face: 1,
    })
    // A mentioned card always says which face; a printing never does.
    expect(selectedState("v3:ref:l:1030:zh:0:1030:zh:0", "1081")).toBeNull()
    expect(selectedState("v3:ref:l:1030:zh:0:1030:zh:0", "1081:x")).toBeNull()
    expect(selectedState("v3:ref:l:1030:zh:0:1030:zh:0", "1081:1:2")).toBeNull()
    expect(selectedState("v3:print:l:1002:zh:0:1002:zh:0", "1102:1")).toBeNull()
  })
})

describe("the language buttons of a list of candidates", () => {
  const USER = "123456789012345678"

  it("carry the query, the two languages and the asker, and read back", () => {
    const control = { uiLang: "zh-Hant", lang: "en", userId: USER, query: "CP05-LD" } as const
    expect(encodeListId(control)).toBe(`v3:list:zh:en:${USER}:CP05-LD`)
    expect(decodeListId(`v3:list:zh:en:${USER}:CP05-LD`)).toEqual(control)
    // Without an asker the place stays, empty; a query keeps the colons it has.
    const open = { uiLang: "ja", lang: "zh-Hant", query: "a:b:c" } as const
    expect(encodeListId(open)).toBe("v3:list:ja:zh::a:b:c")
    expect(decodeListId("v3:list:ja:zh::a:b:c")).toEqual(open)
    expect(() => encodeListId({ ...control, userId: "me" })).toThrow(RangeError)
  })

  it("are left out for a query too long for a custom_id", () => {
    const fits = "x".repeat(100 - `v3:list:zh:en:${USER}:`.length)
    const control = { uiLang: "zh-Hant", lang: "en", userId: USER } as const
    expect(encodeListId({ ...control, query: fits })).toHaveLength(100)
    expect(encodeListId({ ...control, query: `${fits}x` })).toBeNull()
  })

  it("read as nothing else, and nothing else reads as them", () => {
    for (const id of [
      "v3:list:zh:en:",
      "v3:list:zh:en",
      "v3:list:zh:xx::BP01",
      "v3:list:xx:en::BP01",
      "v3:list:zh:en:me:BP01",
      "v2:list:zh:en::BP01",
      "v3:show:l:1030:zh:0:1030:zh:0",
    ])
      expect(decodeListId(id), id).toBeNull()
    expect(decodeCustomId("v3:list:zh:en::BP01")).toBeNull()
  })
})
