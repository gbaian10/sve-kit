import type { CardData } from "../data/load"
import { readCardView } from "../reply/card"
import { type CardState, decodeCustomId, type ImageSize } from "../reply/custom-id"
import { choicesBox } from "../reply/message"
import { stringsOf } from "../reply/strings"
import { choiceOf, DEFAULT_LANG, replyForQuery, type RespondOptions } from "../respond"
import type { Hit } from "../search/lookup"
import {
  listPriceReply,
  plainPriceReply,
  priceControlId,
  priceReply,
  type PriceReply,
  type PriceSort,
  readPriceControl,
} from "./preview"
import type { PrivatePrices } from "./source"

// From text to price previews, by the look-up rules of a card query. Nothing Discord-specific:
// this is what the adapter, the command-line trial and the tests call.

/** The printing a hit names, in the language of the hit: what a price preview opens. */
function hitState(data: CardData, hit: Hit): CardState | null {
  const intId = data.regions[hit.region].catalog.summary(hit.printingId)?.intId
  return intId === undefined ? null : { intId, lang: hit.lang, face: 0 }
}

/** How a preview is drawn besides its printing: what a control carries, or the look-up's note. */
interface PriceLook {
  readonly note?: string | undefined
  readonly sort?: PriceSort
  readonly imageSize?: ImageSize
  readonly controls?: boolean
}

async function drawPrice(
  data: CardData,
  state: CardState,
  options: PriceRespondOptions,
  look: PriceLook = {},
): Promise<PriceReply> {
  const lang = options.defaultLang ?? DEFAULT_LANG
  const view = await readCardView(data, state)
  if (!view) return plainPriceReply(stringsOf(lang).dataUpdated)
  const index = data.regions[view.region].catalog.index
  const home = index.card(view.cardId)?.["home_set_id"]
  const family = typeof home === "string" ? index.family(home)?.["code"] : undefined
  const prices = await options.loadPrices?.(typeof family === "string" ? family : undefined)
  return priceReply(view, {
    ...options,
    lang,
    ...(prices === undefined ? {} : { prices }),
    ...(look.sort === undefined ? {} : { sort: look.sort }),
    ...(look.imageSize === undefined ? {} : { imageSize: look.imageSize }),
    ...(look.controls === undefined ? {} : { controls: look.controls }),
    image: (await options.hasImage?.(view.imagePath)) === true,
    ...(look.note === undefined ? {} : { note: look.note }),
  })
}

export interface PriceRespondOptions extends RespondOptions {
  /** Reads the quotes of a family of sets; without it a preview says they are unavailable. */
  readonly loadPrices?: (family: string | undefined) => Promise<PrivatePrices>
  /** The order of shops when quotes are listed shop by shop; see the price preview. */
  readonly shopOrder?: readonly string[]
}

export async function replyToPriceQuery(
  data: CardData,
  query: string,
  options: PriceRespondOptions = {},
): Promise<PriceReply> {
  return replyForQuery<PriceReply>(data, query, options, {
    state: hitState,
    card: (state, note) => drawPrice(data, state, options, { note }),
    // The box of a card look-up's candidates, without its languages: a preview has no
    // language to switch, so its list reads in the one the preview will.
    choices: (hits, list) =>
      listPriceReply(
        choicesBox(
          hits.flatMap((hit) => choiceOf(data, hit, hitState) ?? []),
          list,
          (state) => priceControlId("show", state, options.userId),
        ),
      ),
    plain: plainPriceReply,
  })
}

/** The preview of one printing, as `/sve-price` draws a suggestion picked for it. */
export async function replyToPriceState(
  data: CardData,
  state: CardState,
  options: PriceRespondOptions = {},
): Promise<PriceReply> {
  return drawPrice(data, { intId: state.intId, lang: state.lang, face: state.face }, options)
}

export async function replyToPriceCommand(
  data: CardData,
  value: string,
  options: PriceRespondOptions = {},
): Promise<PriceReply> {
  const picked = decodeCustomId(value)
  return picked ? replyToPriceState(data, picked, options) : replyToPriceQuery(data, value, options)
}

export async function replyToPriceControl(
  data: CardData,
  customId: string,
  selection: string | undefined,
  options: PriceRespondOptions = {},
): Promise<PriceReply | null> {
  const control = readPriceControl(customId, selection)
  if (!control || control.state.action === "card" || control.state.userId !== options.userId)
    return null
  const { state, sort } = control
  const selected = data.printingByIntId.get(state.intId)
  const current = data.printingByIntId.get(state.origin.intId)
  if (!current || selected?.cardId !== current.cardId || selected.region !== current.region)
    return null
  return drawPrice(data, state, options, {
    sort,
    ...(state.imageSize === undefined ? {} : { imageSize: state.imageSize }),
    // Hiding the controls draws what is shown once more, with nothing to press.
    controls: state.action !== "close",
  })
}
