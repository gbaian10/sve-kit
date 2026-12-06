import type { TextLang } from "../../../web/src/domain/search"

// Everything a button or select needs to redraw a card travels in its `custom_id`, so the bot
// keeps no state and old messages keep working across restarts:
//   v3:<action>:<image>:<int_id>:<lang>:<face>:<origin int_id>:<origin lang>:<origin face>[:<user id>]
// The printing's permanent integer fixes card, region and printing, and survives snapshot
// updates. The origin is the state the reply first showed, which is where "reset" returns.
// `<image>` is how the card image is drawn (`l` large, `s` small): a choice about the reply,
// not the card, so every control carries it along and "reset" keeps it.

const VERSION = "v3"
const ACTIONS = [
  "show",
  "lang",
  "face",
  "evolve",
  "print",
  "ref",
  "reset",
  "image",
  "close",
  "price",
] as const
/**
 * What the control does. All but `close` and `price` redraw the message as the state they
 * carry; the action keeps ids within one message distinct and tells logs which control was used.
 * `print` and `ref` also sit on selects (printings, cards the text mentions), whose chosen option
 * value replaces the `int_id`. `image` carries the other image size. `close` takes the controls
 * off the message and leaves the card as it is shown. `price` leaves the message alone and opens
 * the quotes of the printing shown, privately, for whoever pressed it.
 */
export type Action = (typeof ACTIONS)[number]

/**
 * Where the card image goes: `large` across the card under its name, `small` beside the name,
 * where a click opens it full size.
 */
export type ImageSize = "large" | "small"
export const IMAGE_SIZES: readonly ImageSize[] = ["large", "small"]
const IMAGE_CODES = { large: "l", small: "s" } as const satisfies Record<ImageSize, string>

const LANG_CODES = { ja: "ja", en: "en", "zh-Hant": "zh" } as const satisfies Record<
  TextLang,
  string
>
const LANGS = new Map<string, TextLang>(
  Object.entries(LANG_CODES).map(([lang, code]) => [code, lang as TextLang]),
)

export interface CardState {
  /** The printing's permanent `int_id`. */
  readonly intId: number
  readonly lang: TextLang
  /** Index of the face shown (0 = front). */
  readonly face: number
}

export interface ControlState extends CardState {
  readonly action: Action
  /** How the card image is drawn; large when a control does not say. */
  readonly imageSize?: ImageSize
  /** What the reply showed first. */
  readonly origin: CardState
  /** The Discord user who asked, when only they may redraw the public message. */
  readonly userId?: string
}

const MAX_FACE = 9
const INT_ID = /^[1-9]\d{0,15}$/u
const FACE = /^\d$/u
const USER_ID = /^\d{15,20}$/u

function stateParts(state: CardState): string[] {
  if (!Number.isSafeInteger(state.intId) || state.intId <= 0)
    throw new RangeError("int_id must be a positive integer")
  if (!Number.isInteger(state.face) || state.face < 0 || state.face > MAX_FACE)
    throw new RangeError("face out of range")
  return [String(state.intId), LANG_CODES[state.lang], String(state.face)]
}

function readState(intId = "", lang = "", face = ""): CardState | null {
  const textLang = LANGS.get(lang)
  if (
    !Number.isSafeInteger(Number(intId)) ||
    !INT_ID.test(intId) ||
    !FACE.test(face) ||
    textLang === undefined
  )
    return null
  return { intId: Number(intId), lang: textLang, face: Number(face) }
}

/** At most 76 characters; Discord allows 100. */
export function encodeCustomId(control: ControlState): string {
  if (control.userId !== undefined && !USER_ID.test(control.userId))
    throw new RangeError("user id must be a snowflake")
  const parts = [
    VERSION,
    control.action,
    IMAGE_CODES[control.imageSize ?? "large"],
    ...stateParts(control),
    ...stateParts(control.origin),
  ]
  if (control.userId !== undefined) parts.push(control.userId)
  return parts.join(":")
}

/** The state a `custom_id` carries, or null for anything this version did not write. */
export function decodeCustomId(id: string): ControlState | null {
  const [
    version,
    action,
    image,
    intId,
    lang,
    face,
    originId,
    originLang,
    originFace,
    userId,
    ...rest
  ] = id.split(":")
  if (version !== VERSION || rest.length > 0) return null
  if (!(ACTIONS as readonly string[]).includes(action ?? "")) return null
  const imageSize = IMAGE_SIZES.find((size) => IMAGE_CODES[size] === image)
  if (imageSize === undefined) return null
  const state = readState(intId, lang, face)
  const origin = readState(originId, originLang, originFace)
  if (!state || !origin) return null
  if (userId !== undefined && !USER_ID.test(userId)) return null
  return {
    action: action as Action,
    ...state,
    imageSize,
    origin,
    ...(userId !== undefined ? { userId } : {}),
  }
}

/** The option value that picks a mentioned card: the text may name any of its faces. */
export function mentionValue(state: CardState): string {
  return `${String(state.intId)}:${String(state.face)}`
}

/**
 * The state a select asks for: its own `custom_id` with what the chosen option names. A printing
 * is an `int_id` and keeps the face shown; a mentioned card is `<int_id>:<face>`.
 */
export function selectedState(customId: string, value: string | undefined): ControlState | null {
  const state = decodeCustomId(customId)
  if (!state || value === undefined) return null
  const [intId = "", face, ...rest] = value.split(":")
  if (!Number.isSafeInteger(Number(intId)) || !INT_ID.test(intId) || rest.length > 0) return null
  if (state.action !== "ref") return face === undefined ? { ...state, intId: Number(intId) } : null
  return face !== undefined && FACE.test(face)
    ? { ...state, intId: Number(intId), face: Number(face) }
    : null
}

/**
 * The language buttons of a list of candidates. No card is chosen yet, so they carry the query
 * instead, and the look-up is run again:
 *   v3:list:<lang of the reply's own words>:<lang of the names>:<user id, or nothing>:<query>
 */
export interface ListControl {
  /** The language the list is worded in, which stays as it is. */
  readonly uiLang: TextLang
  /** The language the cards are named in, and the one a pick opens in. */
  readonly lang: TextLang
  readonly userId?: string
  readonly query: string
}

const LIST_ACTION = "list"
/** Discord's limit for a `custom_id`. */
const ID_LIMIT = 100

/** Null for a query too long to carry: such a list goes without language buttons. */
export function encodeListId(control: ListControl): string | null {
  if (control.userId !== undefined && !USER_ID.test(control.userId))
    throw new RangeError("user id must be a snowflake")
  const id = [
    VERSION,
    LIST_ACTION,
    LANG_CODES[control.uiLang],
    LANG_CODES[control.lang],
    control.userId ?? "",
    control.query,
  ].join(":")
  return id.length <= ID_LIMIT ? id : null
}

export function decodeListId(id: string): ListControl | null {
  // The query comes last because it may hold colons of its own.
  const [version, action, ui, names, userId, ...query] = id.split(":")
  const uiLang = LANGS.get(ui ?? "")
  const lang = LANGS.get(names ?? "")
  if (version !== VERSION || action !== LIST_ACTION || !uiLang || !lang) return null
  if (userId === undefined || (userId !== "" && !USER_ID.test(userId))) return null
  if (id.length > ID_LIMIT || query.length === 0) return null
  return { uiLang, lang, ...(userId !== "" ? { userId } : {}), query: query.join(":") }
}
