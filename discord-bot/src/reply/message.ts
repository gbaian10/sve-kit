import { normalizeText } from "../../../web/src/domain/normalize"
import type { Region, TextLang } from "../../../web/src/domain/search"
import type { CardView, PrintingOption, RelatedCard } from "./card"
import { CLASS_COLOR } from "./colors"
import {
  type Action,
  type CardState,
  encodeCustomId,
  encodeListId,
  type ImageSize,
  mentionValue,
} from "./custom-id"
import {
  ATTACK_EMOJI,
  classEmoji,
  costEmoji,
  DEFENSE_EMOJI,
  EVOLVE_EMOJI,
  emojiParts,
  type EmojiTable,
  NO_EMOJI,
} from "./emoji"
import { CHOICES_PER_ROW } from "../search/lookup"
import { LANGUAGE_BUTTONS, stringsOf } from "./strings"
import { cardTextToMarkdown, escapeMarkdown, truncate } from "./text"

// A reply as a Components V2 message, in the API's own JSON shape (snake_case), so a Gateway
// reply and an HTTP interaction response can send the same object. No Discord library is
// involved. Such a message has no content and no embeds: everything it shows is a component.

export interface Button {
  type: 2
  /** 1 primary, 2 secondary, 5 link. */
  style: 1 | 2 | 5
  label: string
  /** A standard emoji by its character, or one of the application's by its id. */
  emoji?: { name: string; id?: string }
  custom_id?: string
  url?: string
  disabled?: boolean
}

export interface StringSelect {
  type: 3
  custom_id: string
  placeholder: string
  options: {
    label: string
    value: string
    emoji?: { name: string; id?: string }
    default?: boolean
  }[]
}

export interface ActionRow {
  type: 1
  components: (Button | StringSelect)[]
}

/** Markdown text, as message content is. */
export interface TextDisplay {
  type: 10
  content: string
}

/** A small image beside the text of a section. */
export interface Thumbnail {
  type: 11
  media: { url: string }
  /** Alt text. */
  description?: string
}

/** One to three texts with an accessory at their top right. */
export interface Section {
  type: 9
  components: TextDisplay[]
  accessory: Thumbnail
}

/** Images drawn large, across the container. */
export interface MediaGallery {
  type: 12
  items: { media: { url: string }; description?: string }[]
}

/** A rule between two parts, or with `divider: false` only the gap of one. */
export interface Separator {
  type: 14
  divider?: boolean
  /** 1 small, 2 large. */
  spacing?: 1 | 2
}

export type ContainerChild = TextDisplay | Section | MediaGallery | Separator | ActionRow

/** The box with a coloured bar that holds a card or a list of candidates. */
export interface Container {
  type: 17
  /** The side bar, as an RGB integer. */
  accent_color?: number
  components: ContainerChild[]
}

export interface Reply {
  /** The message's top-level components, in the order they are shown. */
  components: (TextDisplay | Container | ActionRow)[]
  /** Card text can contain anything; nothing in a reply may ping. */
  allowed_mentions: { parse: [] }
  /** A file under the export root to upload under `name`; a component points at it. */
  image?: { name: string; path: string }
}

export interface ReplyContext {
  /** Written into every control, so the adapter can tell the asker from other users. */
  readonly userId?: string
  /** Site origin for links (no trailing slash); without it replies carry no link. */
  readonly siteUrl?: string
}

/** How many mentioned cards get a button each; more than that go into one select. */
const RELATED_BUTTONS = 3

// Discord's limits: button label, select options, buttons per row, alt text; and for a whole
// Components V2 message, the characters of all its texts together and its components, nested
// ones included.
const LABEL_LIMIT = 80
const OPTION_LIMIT = 25
const ALT_LIMIT = 1024
export const TEXT_LIMIT = 4000
export const COMPONENT_LIMIT = 40

/** A card name in the heading; real names stay far below it. */
const NAME_LIMIT = 200
/**
 * Parts of a card text shown apart, each under a rule; any further ones share the last part, so
 * a card with many sections stays within the component limit.
 */
const PART_LIMIT = 4

const LANGS: readonly TextLang[] = ["ja", "en", "zh-Hant"]

function control(
  action: Action,
  state: CardState,
  origin: CardState,
  context: ReplyContext,
  imageSize?: ImageSize,
): string {
  return encodeCustomId({
    action,
    ...state,
    ...(imageSize !== undefined ? { imageSize } : {}),
    origin,
    ...(context.userId !== undefined ? { userId: context.userId } : {}),
  })
}

/**
 * One of the three language buttons, alike on a card and on a list of candidates: the language
 * shown stands out and cannot be pressed again.
 */
function languageButton(lang: TextLang, current: boolean, customId: string): Button {
  return {
    type: 2,
    style: current ? 1 : 2,
    label: LANGUAGE_BUTTONS[lang].label,
    emoji: { name: LANGUAGE_BUTTONS[lang].emoji },
    custom_id: customId,
    ...(current ? { disabled: true } : {}),
  }
}

const text = (content: string): TextDisplay => ({ type: 10, content })
const RULE: Separator = { type: 14 }

/**
 * The top of a box that shows a card with its image: the image large across the box under the
 * heading, or small beside the heading and the facts, where a click opens it full size.
 */
export function pictured(
  heading: string,
  facts: string,
  picture: { name: string; alt: string },
  imageSize: ImageSize,
): ContainerChild[] {
  const media = {
    media: { url: `attachment://${picture.name}` },
    description: truncate(picture.alt, ALT_LIMIT),
  }
  const rest = facts === "" ? [] : [text(facts)]
  return imageSize === "small"
    ? [{ type: 9, components: [text(heading), ...rest], accessory: { type: 11, ...media } }]
    : [text(heading), { type: 12, items: [media] }, ...rest]
}

/** The button that draws the image the other size: named for what pressing it gives. */
export function imageSizeButton(
  lang: TextLang,
  imageSize: ImageSize,
  idFor: (size: ImageSize) => string,
): Button {
  const strings = stringsOf(lang)
  return {
    type: 2,
    style: 2,
    label: imageSize === "large" ? strings.smallImage : strings.largeImage,
    custom_id: idFor(imageSize === "large" ? "small" : "large"),
  }
}

/** The button that takes the controls off a message for good. */
export function closeButton(lang: TextLang, customId: string): Button {
  return { type: 2, style: 2, label: stringsOf(lang).close, custom_id: customId }
}

/**
 * The printings a select can offer: Discord's limit of them, with the current one in the last
 * place when it is past that, so it stays selectable.
 */
export function listedPrintings(printings: readonly PrintingOption[]): readonly PrintingOption[] {
  const first = printings.slice(0, OPTION_LIMIT)
  return printings.length <= OPTION_LIMIT || first.some((printing) => printing.current)
    ? first
    : [...first.slice(0, OPTION_LIMIT - 1), ...printings.filter((printing) => printing.current)]
}

/** A reply that is one line of text, drawn like ordinary message content. */
export function plainReply(content: string): Reply {
  return { components: [text(truncate(content, TEXT_LIMIT))], allowed_mentions: { parse: [] } }
}

type Component = Container | ContainerChild | Button | StringSelect | Thumbnail

/** Every component of a message, nested ones included: what Discord counts against its limit. */
export function componentsOf(reply: Pick<Reply, "components">): Component[] {
  const inside = (item: Container | ContainerChild): Component[] => {
    if (item.type === 17) return [item, ...item.components.flatMap(inside)]
    if (item.type === 1) return [item, ...item.components]
    if (item.type === 9) return [item, ...item.components, item.accessory]
    return [item]
  }
  return reply.components.flatMap(inside)
}

export interface CardReplyOptions extends ReplyContext {
  /** A line above the card, e.g. "maybe you meant …". */
  readonly note?: string
  /** Attach the card image: the caller has checked that `view.imagePath` exists. */
  readonly image?: boolean
  /** The application's emojis; a marker or icon without one is written as text. */
  readonly emoji?: EmojiTable
  /** What the reply showed first, where "reset" returns; this card when it is the first. */
  readonly origin?: CardState
  /**
   * Add the button that takes the controls off the message for good. For a reply everyone sees:
   * a private one already has Discord's own "dismiss".
   */
  readonly closable?: boolean
  /** `false` draws the card alone, as it stays once its controls were taken off. */
  readonly controls?: boolean
  readonly imageSize?: ImageSize
  /**
   * Add the button that opens the printing's quotes privately. For a reply where those who
   * see it may be allowed them: the adapter still asks each presser.
   */
  readonly offersPrices?: boolean
}

const SEPARATOR = " · "

export function cardReply(view: CardView, options: CardReplyOptions = {}): Reply {
  const strings = stringsOf(view.state.lang)
  const emoji = options.emoji ?? NO_EMOJI
  const origin = options.origin ?? view.state
  const imageSize = options.imageSize ?? "large"
  // Every control keeps the image as it is drawn now; only the button that changes it does not.
  const to = (action: Action, state: CardState, size = imageSize) =>
    control(action, state, origin, options, size)
  // Class, type and traits in one bold line, the way a card's type line reads.
  const kind = [view.classLabel, view.typeLabel, ...view.kinds, view.traits.join(" / ")]
    .filter((part) => part !== undefined && part !== "")
    .join(SEPARATOR)
  const icon = (base: string | undefined) => (base === undefined ? undefined : emoji.get(base))
  const attack = emoji.get(ATTACK_EMOJI)
  const defense = emoji.get(DEFENSE_EMOJI)
  const numbers = [
    view.cost === null ? undefined : (icon(costEmoji(view.cost)) ?? strings.cost(view.cost)),
    view.attack === null || view.defense === null
      ? undefined
      : attack !== undefined && defense !== undefined
        ? `${attack} ${String(view.attack)}\u2003${defense} ${String(view.defense)}`
        : `${String(view.attack)}/${String(view.defense)}`,
  ].filter((part) => part !== undefined)
  const shownPrintings = listedPrintings(view.printings)
  const classIcon = icon(classEmoji(view.designClass))
  // The name is the heading, with the class icon before it.
  const heading = [
    `## ${classIcon === undefined ? "" : `${classIcon} `}${escapeMarkdown(truncate(view.name, NAME_LIMIT))}`,
    // Small print: the printed name is a reference, not the headline.
    ...(view.originalName === undefined
      ? []
      : [`-# ${escapeMarkdown(truncate(view.originalName, NAME_LIMIT))}`]),
  ].join("\n")
  const facts = [
    ...(kind === "" ? [] : [`**${escapeMarkdown(kind)}**`]),
    ...(numbers.length === 0 ? [] : [numbers.join(attack === undefined ? SEPARATOR : "\u2003")]),
  ].join("\n")
  // Small print under the text it describes: which printing this is and where the text is from.
  const footer = `-# ${escapeMarkdown(
    [
      view.cardNo,
      view.rarity,
      strings.region[view.region],
      strings.data(view.dataVersion),
      view.translation?.machine === true ? strings.machineTranslation : undefined,
      view.translation?.lowConfidence === true ? strings.needsProofreading : undefined,
    ]
      .filter((part) => part !== undefined)
      .join(SEPARATOR),
  )}`
  const controls = options.controls !== false
  // Cards the text mentions: Discord cannot make words in a text act on the bot, so each gets
  // a control under the card instead.
  const related = view.related.slice(0, OPTION_LIMIT)
  // The two rows whose controls are names and numbers of other cards say what they list, in
  // small print above them. A select also says how many, since it shows one at a time.
  const relatedCaption =
    !controls || related.length === 0
      ? undefined
      : `-# ${related.length > RELATED_BUTTONS ? strings.counted(strings.related, view.related.length) : strings.related}`
  const printingsCaption =
    !controls || shownPrintings.length <= 1
      ? undefined
      : `-# ${[
          strings.counted(strings.printings, view.printings.length),
          ...(view.printings.length > shownPrintings.length
            ? [strings.printingsListed(shownPrintings.length)]
            : []),
        ].join(SEPARATOR)}`
  const parts =
    view.effect === null
      ? [strings.textUnavailable]
      : view.effect.length === 0
        ? [strings.noText]
        : // A rule between the parts, as the site draws one: the effect, then each token's
          // definition.
          [
            ...view.effect.slice(0, PART_LIMIT - 1),
            ...(view.effect.length < PART_LIMIT ? [] : [view.effect.slice(PART_LIMIT - 1)]),
          ].map((part) =>
            (typeof part === "string" ? [part] : part)
              .map((piece) => cardTextToMarkdown(piece, emoji))
              .join("\n\n"),
          )
  // Everything else is short and fixed; the card text gets what is left of the message's limit.
  let room =
    TEXT_LIMIT -
    (options.image !== true && facts !== "" ? 1 : 0) -
    [options.note, heading, facts, footer, relatedCaption, printingsCaption].reduce(
      (used, part) => used + (part?.length ?? 0),
      0,
    )
  const effect: ContainerChild[] = []
  for (const part of parts) {
    if (room <= 1) break
    const shown = truncate(part, room)
    room -= shown.length
    effect.push(...(effect.length > 0 ? [RULE] : []), text(shown))
  }
  const imageName = `${String(view.state.intId)}${view.state.face > 0 ? `-f${String(view.state.face)}` : ""}.webp`
  const top: ContainerChild[] =
    options.image !== true
      ? [text(facts === "" ? heading : `${heading}\n${facts}`)]
      : pictured(heading, facts, { name: imageName, alt: view.name }, imageSize)

  // Only the languages the card can be read in: no button that would change nothing.
  const languages: Button[] = LANGS.flatMap((lang) => {
    const target = view.languages[lang]
    return target === null
      ? []
      : [languageButton(lang, view.state.lang === lang, to("lang", target))]
  })
  const extras: Button[] = []
  // Both directions carry the Evolve icon of card text: the pair is one card and its evolution.
  const evolveIcon = icon(EVOLVE_EMOJI)
  const evolveEmoji = evolveIcon === undefined ? undefined : emojiParts(evolveIcon)
  if (view.evolve)
    extras.push({
      type: 2,
      style: 2,
      label: view.evolve.to === "evolved" ? `${strings.evolved} ▶` : `◀ ${strings.base}`,
      ...(evolveEmoji !== undefined ? { emoji: evolveEmoji } : {}),
      custom_id: to("evolve", view.evolve.state),
    })
  if (view.faceCount > 1)
    extras.push({
      type: 2,
      style: 2,
      label: strings.otherFace,
      custom_id: to("face", { ...view.state, face: (view.state.face + 1) % view.faceCount }),
    })
  // Nothing to go back to while the reply still shows what it started with. Reading it in
  // another language is not leaving it: the button is for another printing, face or card,
  // which is when the language the reply started in would not lead back there.
  const back = view.languages[origin.lang]
  if (!back || back.intId !== origin.intId || back.face !== origin.face)
    extras.push({
      type: 2,
      style: 2,
      label: `↺ ${strings.reset}`,
      custom_id: to("reset", origin),
    })
  // What is about the reply as a whole, not the card, sits under the box in a row of its own:
  // the site link, the quotes, the image size and the button that removes the controls.
  const outside: Button[] = []
  if (options.siteUrl !== undefined)
    outside.push({
      type: 2,
      style: 5,
      // Discord draws its own "leaves Discord" mark on a link button.
      label: strings.openSite,
      url: `${options.siteUrl}${view.sitePath}`,
    })
  if (options.offersPrices === true)
    outside.push({
      type: 2,
      style: 2,
      label: strings.viewPrices,
      custom_id: to("price", view.state),
    })
  if (options.image === true)
    outside.push(
      imageSizeButton(view.state.lang, imageSize, (size) => to("image", view.state, size)),
    )
  if (options.closable === true) outside.push(closeButton(view.state.lang, to("close", view.state)))
  // The first row in the box is the languages, when there is another one to read the card in.
  const rows: ContainerChild[] = languages.length > 1 ? [{ type: 1, components: languages }] : []
  // The second row is what this card adds, and is absent when it adds nothing.
  if (extras.length > 0) rows.push({ type: 1, components: extras })
  // Two different cards can share a name (a card and a token); then the number tells them apart.
  const distinct = new Set(related.map((card) => card.name)).size === related.length
  // Each carries its class icon, as the heading of that card's reply does.
  const classOf = (card: RelatedCard) => {
    const classIcon = icon(classEmoji(card.designClass))
    const parts = classIcon === undefined ? undefined : emojiParts(classIcon)
    return parts === undefined ? {} : { emoji: parts }
  }
  if (relatedCaption !== undefined) rows.push(text(relatedCaption))
  if (related.length > 0 && related.length <= RELATED_BUTTONS)
    rows.push({
      type: 1,
      components: related.map((card) => ({
        type: 2,
        style: 2,
        label: truncate(distinct ? card.name : `${card.name} · ${card.cardNo}`, LABEL_LIMIT),
        ...classOf(card),
        custom_id: to("ref", card.state),
      })),
    })
  else if (related.length > RELATED_BUTTONS)
    rows.push({
      type: 1,
      components: [
        {
          type: 3,
          custom_id: to("ref", view.state),
          placeholder: strings.related,
          options: related.map((card) => ({
            label: truncate(`${card.name} · ${card.cardNo}`, LABEL_LIMIT),
            value: mentionValue(card.state),
            ...classOf(card),
          })),
        },
      ],
    })
  if (printingsCaption !== undefined) rows.push(text(printingsCaption))
  if (shownPrintings.length > 1)
    rows.push({
      type: 1,
      components: [
        {
          type: 3,
          custom_id: to("print", view.state),
          placeholder: strings.printings,
          options: shownPrintings.map((printing) => ({
            label: truncate(
              [printing.cardNo, printing.rarity].filter(Boolean).join(" "),
              LABEL_LIMIT,
            ),
            value: String(printing.intId),
            ...(printing.current ? { default: true } : {}),
          })),
        },
      ],
    })
  return {
    components: [
      ...(options.note !== undefined ? [text(options.note)] : []),
      {
        type: 17,
        accent_color: CLASS_COLOR[view.designClass],
        // The card, then what can be done with it: the controls sit in the same box.
        components: [
          ...top,
          RULE,
          ...effect,
          text(footer),
          ...(controls && rows.length > 0 ? [RULE, ...rows] : []),
        ],
      },
      // Taking the controls off takes this row along: the card alone is what stays.
      ...(controls && outside.length > 0 ? [{ type: 1 as const, components: outside }] : []),
    ],
    allowed_mentions: { parse: [] },
    ...(options.image === true ? { image: { name: imageName, path: view.imagePath } } : {}),
  }
}

export interface Choice {
  readonly state: CardState
  readonly name: string
  readonly cardNo: string
}

export interface ChoicesReplyOptions extends ReplyContext {
  /** The language the list is worded in. */
  readonly lang: TextLang
  readonly query: string
  /** Cards that matched, of which `choices` are offered. */
  readonly total: number
  readonly searchRegion?: Region
  /** The language of the names, and of the card a pick opens: the one button that stands out. */
  readonly nameLang?: TextLang
  /** The languages any of the candidates can be read in; without them the list has no such row. */
  readonly languages?: readonly TextLang[]
}

/** The box of a list of candidates, whichever kind of message carries it. */
export interface ChoicesBox {
  type: 17
  components: (TextDisplay | ActionRow)[]
}

/**
 * A list of candidates, alike for every look-up: in a box, the line that asks to pick, the
 * candidates `CHOICES_PER_ROW` to a row, the link to all of them in a row of its own when only
 * the first row of many is offered, and last the languages to read the names in. Those are
 * the ones any candidate has; one alone is no choice and gets no row, and neither does a query
 * too long for a language button to carry.
 */
export function choicesBox(
  choices: readonly Choice[],
  options: ChoicesReplyOptions,
  choiceId = (state: CardState) => control("show", state, state, options),
): ChoicesBox {
  const strings = stringsOf(options.lang)
  const query = escapeMarkdown(options.query)
  const rest = options.total - choices.length
  // In the order the search gave them: the better match first.
  const buttons: Button[] = choices.map((choice) => ({
    type: 2,
    style: 2,
    label: truncate(`${choice.name} · ${choice.cardNo}`, LABEL_LIMIT),
    // The card picked is where that reply starts.
    custom_id: choiceId(choice.state),
  }))
  const rows: Button[][] = []
  for (let start = 0; start < buttons.length; start += CHOICES_PER_ROW)
    rows.push(buttons.slice(start, start + CHOICES_PER_ROW))
  if (rest > 0 && options.siteUrl !== undefined) {
    const edition = options.searchRegion === "en" ? "&ed=en" : ""
    const searchUrl = (value: string) =>
      `${options.siteUrl}/cards?q=${encodeURIComponent(value.toWellFormed())}${edition}`
    let url = searchUrl(options.query)
    if (url.length > 512) url = searchUrl(normalizeText(options.query))
    if (url.length <= 512) rows.push([{ type: 2, style: 5, label: strings.seeAll, url }])
  }
  const asks = [
    strings.choose(query, options.total),
    ...(rest > 0 ? [strings.more(rest)] : []),
  ].join("\n")
  const offered = LANGS.filter((lang) => options.languages?.includes(lang))
  const languages: Button[] = []
  for (const lang of offered.length > 1 ? offered : []) {
    const id = encodeListId({
      uiLang: options.lang,
      lang,
      ...(options.userId !== undefined ? { userId: options.userId } : {}),
      query: options.query,
    })
    if (id !== null) languages.push(languageButton(lang, lang === options.nameLang, id))
  }
  return {
    type: 17,
    components: [
      text(truncate(asks, TEXT_LIMIT)),
      ...rows.map((row) => ({ type: 1 as const, components: row })),
      // Every language fits or none does: the ids differ in the language code alone.
      ...(languages.length === offered.length && languages.length > 0
        ? [{ type: 1 as const, components: languages }]
        : []),
    ],
  }
}

/** The candidates of a card look-up; pressing one redraws the message as that card. */
export function choicesReply(choices: readonly Choice[], options: ChoicesReplyOptions): Reply {
  return { components: [choicesBox(choices, options)], allowed_mentions: { parse: [] } }
}
