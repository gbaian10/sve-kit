import type { TextLang } from "../../web/src/domain/search"
import type { CardData } from "./data/load"
import { parseCardQueries } from "./parse"
import { defaultPrinting, listedNumber, readCardView } from "./reply/card"
import {
  type CardState,
  decodeCustomId,
  encodeCustomId,
  type ImageSize,
  type ListControl,
} from "./reply/custom-id"
import type { EmojiTable } from "./reply/emoji"
import {
  cardReply,
  type Choice,
  choicesReply,
  type ChoicesReplyOptions,
  plainReply,
  type Reply,
  type ReplyContext,
} from "./reply/message"
import { stringsOf } from "./reply/strings"
import { escapeMarkdown, truncate } from "./reply/text"
import { type Hit, lookup, nameRegion } from "./search/lookup"

// From text to replies. Everything Discord-specific stays in the adapter; this is what the
// command-line trial and the tests call.

export interface RespondOptions extends ReplyContext {
  /** Reader language for wording and ambiguous names. */
  readonly defaultLang?: TextLang
  /** Whether a card image exists under the export root; without it replies carry no image. */
  readonly hasImage?: (path: string) => boolean | Promise<boolean>
  /** The application's emojis, for the icons in card replies. */
  readonly emoji?: EmojiTable
  /** What the reply showed first, when this redraws an earlier reply. */
  readonly origin?: CardState
  /** The reply is one everyone sees: card replies get the button that removes their controls. */
  readonly closable?: boolean
  /** `false` draws a card alone, as it stays once its controls were taken off. */
  readonly controls?: boolean
  readonly imageSize?: ImageSize
  /** The language a list of candidates names its cards in, when a language button chose it. */
  readonly listLang?: TextLang
  /** Card replies get the button that opens the printing's quotes privately. */
  readonly offersPrices?: boolean
}

export const DEFAULT_LANG: TextLang = "zh-Hant"

const NAME_LANGS: readonly TextLang[] = ["ja", "en", "zh-Hant"]

type StateOf = (data: CardData, hit: Hit) => CardState | null

/** A candidate: named in the language of the hit, so the list reads like what was typed. */
export function choiceOf(data: CardData, hit: Hit, stateOf: StateOf): Choice | null {
  const state = stateOf(data, hit)
  const summary = data.regions[hit.region].catalog.summary(hit.printingId)
  if (!state || !summary) return null
  const { original, translations } = summary.name
  const translated = hit.lang === original.lang ? undefined : translations[hit.lang]
  return {
    state,
    name: translated ?? original.text,
    cardNo: listedNumber(summary, translated === undefined ? original.lang : hit.lang),
  }
}

/**
 * A candidate as the list reads in one language: named in it, and opening the printing that
 * language's button on the card would lead to. Japanese and Traditional Chinese read on the JP
 * printing, English on the EN one. A card without that text opens as the printing that
 * matched; a name without that translation stays as it is printed.
 */
function choiceIn(data: CardData, hit: Hit, lang: TextLang): Choice | null {
  const matched = data.regions[hit.region].catalog.summary(hit.printingId)
  if (!matched) return null
  const record = data.records.byId.get(hit.cardId)
  const printingIn = (region: "jp" | "en") =>
    region === hit.region ? hit.printingId : defaultPrinting(record, region)
  const region =
    lang === "en" ? "en" : lang === "ja" || printingIn("jp") !== undefined ? "jp" : "en"
  const printingId = printingIn(region)
  const summary =
    printingId === undefined ? undefined : data.regions[region].catalog.summary(printingId)
  const name = (source: typeof matched) =>
    source.name.original.lang === lang ? source.name.original.text : source.name.translations[lang]
  const named = summary === undefined ? undefined : name(summary)
  const intId = named === undefined ? undefined : summary?.intId
  const state: CardState | null =
    intId !== undefined
      ? { intId, lang, face: 0 }
      : matched.intId !== undefined
        ? { intId: matched.intId, lang: hit.region === "jp" ? "ja" : "en", face: 0 }
        : null
  if (!state) return null
  return {
    state,
    name: named ?? name(matched) ?? matched.name.original.text,
    // A number typed stays as it was typed; a name shows the number of the printing it opens.
    cardNo:
      hit.matched === undefined || named === undefined || summary === undefined
        ? listedNumber(matched, state.lang)
        : listedNumber(summary, lang),
  }
}

function openingChoice(data: CardData, hit: Hit): Choice | null {
  // Lookup already chose the regional printing. A Chinese name requests its translation.
  const printed = hit.region === "jp" ? "ja" : "en"
  const lang = hit.matched !== undefined && hit.lang === "zh-Hant" ? hit.lang : printed
  return choiceIn(data, hit, lang)
}

/**
 * The list of a card look-up. Its names start in the language of the name typed; a card
 * number, whole or its first characters, says nothing of that, so its list starts in Japanese
 * as a card opens, or in English for an EN number. A language button then says otherwise.
 */
function cardChoices(
  data: CardData,
  hits: readonly Hit[],
  options: ChoicesReplyOptions & { readonly listLang?: TextLang },
): Reply {
  const [first] = hits
  const named = new Map(
    NAME_LANGS.map((lang) => [lang, hits.flatMap((hit) => choiceIn(data, hit, lang) ?? [])]),
  )
  // A language none of the cards listed can be read in gets no button: it would change nothing.
  const languages = NAME_LANGS.filter((lang) =>
    named.get(lang)?.some((choice) => choice.state.lang === lang),
  )
  const original = first?.matchedLang ?? (first?.region === "en" ? "en" : "ja")
  const baseline = languages.includes(original) ? original : (languages[0] ?? original)
  let nameLang = baseline
  if (options.listLang !== undefined && languages.includes(options.listLang)) {
    nameLang = options.listLang
  } else if (
    first?.matchedLang !== undefined &&
    first.lang !== original &&
    languages.includes(first.lang)
  ) {
    // The reader's language settled the first name. Where it chose that card's printing too,
    // the list is one typed in it; otherwise only a language button moves a candidate to another.
    const record = data.records.byId.get(first.cardId)
    const changedRegion = record && nameRegion(record, original) !== first.region
    const before = named.get(baseline) ?? []
    const after = named.get(first.lang) ?? []
    if (
      changedRegion ||
      (before.length === after.length &&
        before.every((choice, index) => choice.state.intId === after[index]?.state.intId))
    )
      nameLang = first.lang
  }
  return choicesReply(named.get(nameLang) ?? [], { ...options, nameLang, languages })
}

/** The card a state points at, drawn as a reply; null when the snapshot lacks it. */
export async function cardOfState(
  data: CardData,
  state: CardState,
  options: RespondOptions = {},
  note?: string,
): Promise<Reply | null> {
  const view = await readCardView(data, state, options.origin)
  if (!view) return null
  const image = (await options.hasImage?.(view.imagePath)) === true
  return cardReply(view, {
    ...(options.userId !== undefined ? { userId: options.userId } : {}),
    ...(options.siteUrl !== undefined ? { siteUrl: options.siteUrl } : {}),
    ...(note !== undefined ? { note } : {}),
    ...(options.emoji !== undefined ? { emoji: options.emoji } : {}),
    ...(options.origin !== undefined ? { origin: options.origin } : {}),
    ...(options.closable === true ? { closable: true } : {}),
    ...(options.controls === false ? { controls: false } : {}),
    ...(options.imageSize !== undefined ? { imageSize: options.imageSize } : {}),
    ...(options.offersPrices === true ? { offersPrices: true } : {}),
    image,
  })
}

/** The card a state points at, drawn as a reply; "search again" when the snapshot lacks it. */
export async function replyToState(
  data: CardData,
  state: CardState,
  options: RespondOptions = {},
  note?: string,
): Promise<Reply> {
  return (
    (await cardOfState(data, state, options, note)) ?? plainReply(stringsOf(state.lang).dataUpdated)
  )
}

/** One query, the contents of a `[[…]]` or the text of `/sve-card`, answered with a card. */
export async function replyToQuery(
  data: CardData,
  query: string,
  options: RespondOptions = {},
): Promise<Reply> {
  return replyForQuery(data, query, options, {
    state: (data, hit) => openingChoice(data, hit)?.state ?? null,
    card: (state, note) => replyToState(data, state, options, note),
    choices: (hits, list) =>
      cardChoices(data, hits, {
        ...list,
        ...(options.listLang !== undefined ? { listLang: options.listLang } : {}),
      }),
    plain: plainReply,
  })
}

/**
 * A language button of a list of candidates: the look-up again, its list named in that
 * language. Should the data have changed under it, this is whatever the query gives now.
 */
export async function replyToListControl(
  data: CardData,
  control: ListControl,
  options: RespondOptions = {},
): Promise<Reply> {
  return replyToQuery(data, control.query, {
    ...options,
    defaultLang: control.uiLang,
    listLang: control.lang,
  })
}

/** How a query's outcome is drawn: a card reply and a price preview follow the same rules. */
export interface Answers<R> {
  /** The printing and language a hit opens as. */
  readonly state: StateOf
  readonly card: (state: CardState, note?: string) => Promise<R>
  /** The list of several hits, worded in `options.lang`. */
  readonly choices: (hits: readonly Hit[], options: ChoicesReplyOptions) => R
  readonly plain: (text: string) => R
}

/**
 * A query answered by the look-up rules: the one card it names, the card it probably means
 * with a line saying so, a list to pick from, or that nothing matches.
 */
export async function replyForQuery<R>(
  data: CardData,
  query: string,
  options: RespondOptions,
  answers: Answers<R>,
): Promise<R> {
  const defaultLang = options.defaultLang ?? DEFAULT_LANG
  const result = lookup(data.records, query, { defaultLang })
  const notFound = () =>
    answers.plain(stringsOf(defaultLang).notFound(escapeMarkdown(result.query)))
  if (result.kind === "none") return notFound()
  if (result.kind === "card") {
    const state = answers.state(data, result.hit)
    if (!state) return notFound()
    if (result.certain) return answers.card(state)
    // "Maybe" names the card as the reader typed it: in that language, not the half-typed input.
    const name =
      choiceOf(data, result.hit, answers.state)?.name ?? result.hit.matched ?? result.query
    return answers.card(state, stringsOf(result.hit.lang).maybe(escapeMarkdown(name)))
  }
  // A hit without a matched name is a card number, whole or its first characters: it says
  // nothing of its reader's language. A name is answered in the language it was typed in.
  const numbers = result.hits.every((hit) => hit.matched === undefined)
  const [first] = result.hits
  // An English name on a JP-only card still searches the site in English.
  const englishWithoutPrinting =
    first?.matchedLang === "en" && !data.records.byId.get(first.cardId)?.entries.en
  return answers.choices(result.hits, {
    ...(options.userId !== undefined ? { userId: options.userId } : {}),
    ...(options.siteUrl !== undefined ? { siteUrl: options.siteUrl } : {}),
    query: result.query,
    total: result.total,
    searchRegion: englishWithoutPrinting ? "en" : (first?.region ?? "jp"),
    lang: numbers ? defaultLang : (first?.lang ?? defaultLang),
  })
}

/** One reply per `[[…]]` in a chat message; an empty list when it has none. */
export async function repliesToMessage(
  data: CardData,
  content: string,
  options: RespondOptions = {},
): Promise<Reply[]> {
  const { queries, ignored } = parseCardQueries(content)
  const replies: Reply[] = []
  for (const query of queries) replies.push(await replyToQuery(data, query, options))
  if (ignored > 0)
    replies.push(plainReply(stringsOf(options.defaultLang ?? DEFAULT_LANG).ignored(ignored)))
  return replies
}

/** Discord's limits for autocomplete: choices per answer and characters per choice name. */
const SUGGESTION_LIMIT = 25
const SUGGESTION_NAME_LIMIT = 100

export interface Suggestion {
  readonly name: string
  /** A card state in `custom_id` form, so picking a suggestion names one printing exactly. */
  readonly value: string
}

/** Autocomplete choices for `/sve-card`: the same rules as a query, listing up to 25 cards. */
export function suggestCards(
  data: CardData,
  text: string,
  options: Pick<RespondOptions, "defaultLang"> = {},
): Suggestion[] {
  const result = lookup(data.records, text, {
    defaultLang: options.defaultLang ?? DEFAULT_LANG,
    choiceLimit: SUGGESTION_LIMIT,
  })
  const hits = result.kind === "card" ? [result.hit] : result.kind === "choices" ? result.hits : []
  return hits.flatMap((hit) => {
    const choice = openingChoice(data, hit)
    if (!choice) return []
    return {
      name: truncate(`${choice.name} · ${choice.cardNo}`, SUGGESTION_NAME_LIMIT),
      value: encodeCustomId({ action: "show", ...choice.state, origin: choice.state }),
    }
  })
}

/** `/sve-card query:<value>`: a picked suggestion shows that printing, typed text is a query. */
export async function replyToCommand(
  data: CardData,
  value: string,
  options: RespondOptions = {},
): Promise<Reply> {
  const picked = decodeCustomId(value)
  return picked
    ? replyToState(data, picked, { ...options, origin: picked.origin })
    : replyToQuery(data, value, options)
}
