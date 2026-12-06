import type { TextLang } from "../../../web/src/domain/search"
import { lowestOffer, offerStale, shownShops } from "../../../web/src/prices/compare"
import { type Offer, shopEntry, type Shops } from "../../../web/src/prices/data"
import { shopLink as productLink } from "../../../web/src/prices/links"
import type { CardView, PrintingOption } from "../reply/card"
import { CLASS_COLOR } from "../reply/colors"
import {
  type CardState,
  decodeCustomId,
  encodeCustomId,
  type ImageSize,
  selectedState,
} from "../reply/custom-id"
import type { EmojiTable } from "../reply/emoji"
import {
  type ActionRow,
  type ChoicesBox,
  closeButton,
  COMPONENT_LIMIT,
  componentsOf,
  type Container,
  type ContainerChild,
  imageSizeButton,
  listedPrintings,
  pictured,
  type Reply,
  type ReplyContext,
  TEXT_LIMIT,
} from "../reply/message"
import { stringsOf } from "../reply/strings"
import { escapeLabel, escapeMarkdown, truncate } from "../reply/text"
import { conditionEmoji } from "./badges"
import type { PrivatePrices } from "./source"

/**
 * A price preview: one Components V2 container with the card, its quotes and the printings
 * to choose from, and under it the row that leads to the site.
 */
export interface PriceReply {
  /** What a preview shows; a row here belongs to the quotes. */
  container: Container
  /** The last rows inside the container: the printings to choose from. */
  components: ActionRow[]
  /** Rows under the container: what is about the reply as a whole, not the quotes. */
  outside?: ActionRow[]
  /** Card text can contain anything; nothing in a reply may ping. */
  allowed_mentions: { parse: [] }
  /** A file under the export root to upload under `name`; the container points at it. */
  image?: { name: string; path: string }
}

/** A preview that is a list to pick from: the box of candidates, coloured as a preview is. */
export function listPriceReply(box: ChoicesBox): PriceReply {
  return {
    container: { ...box, accent_color: CLASS_COLOR.neutral },
    components: [],
    allowed_mentions: { parse: [] },
  }
}

/** A preview that is one text: why there is nothing to show. */
export function plainPriceReply(content: string): PriceReply {
  return {
    container: {
      type: 17,
      accent_color: CLASS_COLOR.neutral,
      components: [{ type: 10, content: truncate(content, TEXT_LIMIT) }],
    },
    components: [],
    allowed_mentions: { parse: [] },
  }
}

/** The top-level components of a preview: the container, then the rows under it. */
export function replyLayout(reply: PriceReply): Reply["components"] {
  return [
    {
      ...reply.container,
      components: [...reply.container.components, ...reply.components],
    },
    ...(reply.outside ?? []),
  ]
}

const PREFIX = "price:"
export const isPriceControl = (id: string): boolean => id.startsWith(PREFIX)

/** How the quotes are ordered: what can be bought cheapest first, or shop by shop. */
const PRICE_SORTS = ["price", "shop"] as const
export type PriceSort = (typeof PRICE_SORTS)[number]
const SORT_CODES: Record<PriceSort, string> = { price: "p", shop: "s" }

/**
 * What a control on a preview does: `show` draws a printing (a candidate, or the quotes in the
 * other order), `print` is the menu of printings, `image` draws the card image the other size
 * and `close` takes the controls off for good. All but `close` carry the look they lead to.
 * `card` leaves the preview as it is and opens the card it prices, in a reply of its own.
 */
const PRICE_ACTIONS = ["show", "print", "image", "close", "card"] as const
type PriceAction = (typeof PRICE_ACTIONS)[number]

/**
 * The id of a control on a preview: the prefix that marks it as one, how the quotes are
 * ordered, and a card control for the printing, which also says how the image is drawn.
 */
export function priceControlId(
  action: PriceAction,
  state: CardState,
  userId?: string,
  sort: PriceSort = "price",
  imageSize: ImageSize = "large",
): string {
  return `${PREFIX}${SORT_CODES[sort]}:${encodeCustomId({
    ...state,
    action,
    imageSize,
    origin: state,
    ...(userId === undefined ? {} : { userId }),
  })}`
}

/**
 * The printing a control asks for, with what it does and how the image is drawn, and the
 * order of its quotes. An id this version did not write reads as none, and the reader is told
 * to search again.
 */
export function readPriceControl(id: string, selection?: string) {
  if (!isPriceControl(id)) return null
  const payload = id.slice(PREFIX.length)
  const sort = PRICE_SORTS.find((item) => payload.startsWith(`${SORT_CODES[item]}:`))
  if (sort === undefined) return null
  const cardId = payload.slice(SORT_CODES[sort].length + 1)
  const current = decodeCustomId(cardId)
  const state = selection === undefined ? current : selectedState(cardId, selection)
  if (!state || !(PRICE_ACTIONS as readonly string[]).includes(state.action)) return null
  // The menu is the one control that takes a choice.
  if ((state.action === "print") !== (selection !== undefined)) return null
  return { state, sort }
}

const COPY = {
  "zh-Hant": {
    off: "查價功能尚未設定。",
    units: "日圓（JPY） · 日本時間（JST）",
    unavailable: "暫時無法讀取報價，請稍後再試。",
    noOffers: "這個版次目前沒有報價。",
    moreOffers: "更多報價請到 svekit 卡片頁查看。",
    asOf: "重驗時間",
    lowest: "最低價",
    basis: "品相 A · 一般 · 有貨 · 未陳舊",
    noLow: "無符合報價",
    otherPrintings: "其他版次最低價",
    otherVariants: "其他商品型態",
    available: "有貨",
    sold: "售完",
    pending: "價格未定",
    confirmed: "確認",
    stale: "（舊）",
    staleReason: "超過店家確認時限（通常 13 小時）或確認時間不明，不計入最低價",
    shopStale: "店家更新延遲",
    paused: "店家暫停更新",
    sealed: "未拆封",
    opened: "已拆封",
    damaged: "有損傷",
    trend: "在 svekit 看走勢",
    sortByShop: "改依店家排列",
    sortByPrice: "改依價格排列",
  },
  ja: {
    off: "価格検索は設定されていません。",
    units: "日本円（JPY） · 日本時間（JST）",
    unavailable: "価格を取得できません。しばらくしてからもう一度お試しください。",
    noOffers: "このバージョンの価格情報はありません。",
    moreOffers: "ほかの価格は svekit のカードページで確認できます。",
    asOf: "再確認",
    lowest: "最安値",
    basis: "状態 A · 通常品 · 在庫あり · 更新期限内",
    noLow: "該当する価格なし",
    otherPrintings: "他のバージョンの最安値",
    otherVariants: "その他の商品形態",
    available: "在庫あり",
    sold: "売り切れ",
    pending: "価格未定",
    confirmed: "確認",
    stale: "（期限切れ）",
    staleReason: "店舗の確認期限（通常13時間）超過または確認時刻不明の価格は最安値の対象外です",
    shopStale: "店舗の更新遅延",
    paused: "店舗の更新停止中",
    sealed: "未開封",
    opened: "開封済み",
    damaged: "傷あり",
    trend: "svekit で価格推移を見る",
    sortByShop: "店舗ごとに並べる",
    sortByPrice: "価格順に並べる",
  },
  en: {
    off: "Price look-ups are not set up.",
    units: "JPY · Japan time (JST)",
    unavailable: "Prices are temporarily unavailable. Please try again later.",
    noOffers: "No quotes for this printing yet.",
    moreOffers: "See the svekit card page for more quotes.",
    asOf: "Revalidated",
    lowest: "Lowest price",
    basis: "Condition A · standard · in stock · current",
    noLow: "No qualifying quotes",
    otherPrintings: "Lowest prices for other printings",
    otherVariants: "Other product variants",
    available: "In stock",
    sold: "Sold out",
    pending: "Price pending",
    confirmed: "Checked",
    stale: "(Old)",
    staleReason:
      "Quotes past the shop’s confirmation window (usually 13 hours), or without a confirmation time, are excluded from the lowest price",
    shopStale: "Shop updates delayed",
    paused: "Shop updates paused",
    sealed: "Sealed",
    opened: "Opened",
    damaged: "Damaged",
    trend: "View price trends on svekit",
    sortByShop: "Group by shop",
    sortByPrice: "Sort by price",
  },
} as const satisfies Record<TextLang, Record<string, string>>

/** What is said instead of a preview when the settings name no source of quotes. */
export const pricesOff = (lang: TextLang): string => COPY[lang].off

/** A small empty line: the gap between groups where a separator would be one component too many. */
const GAP_LINE = `-# ${String.fromCodePoint(0x200b)}`
const GAP_COST = GAP_LINE.length + 1
/** The price column of a quote that was given no price, sold out or yet to be priced. */
const NO_PRICE = "￥—"
// Best first; a graded card is another kind of item and goes after them all.
const CONDITION_ORDER = new Map(
  ["a", "a-", "b", "c", "d", "unknown"].map((condition, index) => [condition, index]),
)
const CONDITION_LABELS = new Intl.Collator("ja")
const YEN = new Intl.NumberFormat("ja-JP", {
  style: "currency",
  currency: "JPY",
})
const JAPAN_TIME = new Intl.DateTimeFormat("sv-SE", {
  timeZone: "Asia/Tokyo",
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
})

/** Better condition first, then cheaper; a quote without a price after those with one. */
function byCondition(left: Offer, right: Offer): number {
  return (
    (CONDITION_ORDER.get(left.condition_group) ?? CONDITION_ORDER.size) -
      (CONDITION_ORDER.get(right.condition_group) ?? CONDITION_ORDER.size) ||
    CONDITION_LABELS.compare(left.condition_group, right.condition_group) ||
    (left.condition_group === "unknown"
      ? CONDITION_LABELS.compare(left.condition_native, right.condition_native)
      : 0) ||
    (left.price ?? Infinity) - (right.price ?? Infinity)
  )
}

/**
 * Where a quote stands when the cheapest way to buy comes first: condition A in stock, the
 * other conditions in stock (however cheap, a worse card is not the same offer), in stock
 * without a price yet, and sold out.
 */
function tier(offer: Offer): number {
  if (!offer.available) return 3
  if (offer.price === null) return 2
  return offer.condition_group === "a" ? 0 : 1
}

interface Group {
  readonly offers: readonly Offer[]
}

/** The quotes by tier, each tier by condition and price. */
function groupsByPrice(offers: readonly Offer[]): Group[] {
  return [0, 1, 2, 3].flatMap((key) => {
    const rows = offers.filter((offer) => tier(offer) === key).sort(byCondition)
    return rows.length > 0 ? [{ offers: rows }] : []
  })
}

/**
 * The quotes shop by shop, each shop's by condition and price. Shops come in the order of
 * their rank, and those of one rank as the price data has them.
 */
function groupsByShop(offers: readonly Offer[], rank: (shop: string) => number): Group[] {
  const shops = [...new Set(offers.map((offer) => offer.shop))]
  return shops
    .map((shop, index) => ({ shop, index, rank: rank(shop) }))
    .sort((left, right) => left.rank - right.rank || left.index - right.index)
    .map(({ shop }) => ({
      offers: offers.filter((offer) => offer.shop === shop).sort(byCondition),
    }))
}

/** A shop's id or name as the settings may write it: letter case and width do not matter. */
const shopKey = (value: string) => value.normalize("NFKC").trim().toLowerCase()

function stockCount(offer: Offer, shops: Shops): string | undefined {
  const note = shopEntry(shops, offer.shop)?.stock_note
  if (offer.stock === null || offer.stock_precision === "none" || note === "none") return undefined
  return `${String(offer.stock)}${offer.stock_precision === "lower_bound" || note === "lower_bound" ? "+" : ""}`
}

/** When a quote was checked, as month, day and time in Japan. */
function confirmed(offer: Offer): string {
  const date = Date.parse(offer.confirmed_at ?? "")
  return Number.isFinite(date) ? JAPAN_TIME.format(date).slice(5) : "—"
}

const printingLabel = (printing: Pick<PrintingOption, "cardNo" | "rarity">) =>
  truncate([printing.cardNo, printing.rarity].filter(Boolean).join(" · "), 80)

interface PriceReplyOptions extends ReplyContext {
  readonly lang: TextLang
  /** How the quotes are ordered; cheapest first unless a control asked for shop by shop. */
  readonly sort?: PriceSort
  /**
   * Shops in the order to list them shop by shop, each named by its id or its name in the
   * price data; the others follow as that data has them.
   */
  readonly shopOrder?: readonly string[]
  readonly image: boolean
  /** Where the card image goes, as on a card reply: large unless a control asked for small. */
  readonly imageSize?: ImageSize
  /** False draws the preview without anything to press: its controls were hidden. */
  readonly controls?: boolean
  /** What loading the quotes gave; without a price book the preview says they are unavailable. */
  readonly prices?: PrivatePrices
  readonly note?: string
  /** The application's emojis; a condition without its badge is written as text. */
  readonly emoji?: EmojiTable
}

export function priceReply(view: CardView, options: PriceReplyOptions): PriceReply {
  const { lang } = options
  const sort = options.sort ?? "price"
  const imageSize = options.imageSize ?? "large"
  const controls = options.controls !== false
  // Every control carries the whole look, so pressing one changes that one thing alone.
  const to = (action: PriceAction, look: { sort?: PriceSort; imageSize?: ImageSize } = {}) =>
    priceControlId(
      action,
      view.state,
      options.userId,
      look.sort ?? sort,
      look.imageSize ?? imageSize,
    )
  const copy = COPY[lang]
  const strings = stringsOf(lang)
  const now = Date.now()
  const live = options.prices && "book" in options.prices ? options.prices : undefined
  const book = live?.book
  const visible = new Set(book ? shownShops(book.index, book.shops) : [])
  const offersFor = (intId: number) =>
    shopEntry(book?.printings ?? {}, String(intId))?.offers.filter(
      (offer) => visible.has(offer.shop) && offer.variant !== undefined,
    ) ?? []
  const offers = offersFor(view.state.intId)
  const best = book && lowestOffer(offers, "a", now, book.index)
  const clean = (value: string, limit: number) =>
    truncate(value.replace(/[\s\p{Cc}]+/gu, " ").trim(), limit)
  const shopOf = (offer: Offer) => book && shopEntry(book.shops, offer.shop)
  const shopName = (offer: Offer) => clean(shopOf(offer)?.name ?? "", 60)
  const price = (value: number) => YEN.format(value)
  const time = (offer: Offer) => {
    const status = book && shopEntry(book.index.shop_status, offer.shop)?.status
    const note =
      status === "stale" ? ` · ${copy.shopStale}` : status === "paused" ? ` · ${copy.paused}` : ""
    const stale =
      book && offerStale(offer, now, book.index) ? `${lang === "en" ? " " : ""}${copy.stale}` : ""
    return `${confirmed(offer)}${stale}${note}`
  }
  // The shop's name, leading to its page for this item where the shop has one.
  const shopLink = (offer: Offer) => {
    const shop = shopOf(offer)
    const cardNo =
      shopEntry(book?.printings ?? {}, String(view.state.intId))?.card_no ?? view.cardNo
    const href =
      shop &&
      productLink(offer, shop, cardNo)?.replace(/[()]/gu, (char) => (char === "(" ? "%28" : "%29"))
    const name = escapeLabel(shopName(offer))
    return href && href.length <= 300 ? `[${name}](${href})` : name
  }
  const variantTags = (offer: Offer) => {
    const variants = {
      sealed: copy.sealed,
      opened: copy.opened,
      damaged: copy.damaged,
    }
    return (offer.variant || "")
      .split("+")
      .filter(Boolean)
      .map((tag) => (Object.hasOwn(variants, tag) ? variants[tag as keyof typeof variants] : tag))
  }
  // Discord text has no colours of its own, so the quotes are told apart by emojis. The
  // condition is a coloured badge, followed by what a badge cannot say: who graded the card
  // and how, a shop's own wording, how the item differs from a plain single. Where the badge
  // is not uploaded the condition is written out.
  const condition = (offer: Offer) => {
    const mark = options.emoji?.get(conditionEmoji(offer.condition_group))
    const [kind, grader, grade] = offer.condition_group.split(":")
    const words = [
      ...(mark === undefined
        ? [
            offer.condition_group === "unknown" && offer.condition_native
              ? offer.condition_native
              : offer.condition_group.toUpperCase(),
          ]
        : kind === "graded" && grader !== undefined && grade !== undefined
          ? [`${grader.toUpperCase()} ${grade}`]
          : offer.condition_group === "unknown" && offer.condition_native
            ? [offer.condition_native]
            : []),
      ...variantTags(offer),
    ].map((item) => escapeLabel(clean(item, 24)))
    return mark === undefined ? words.join(" · ") : [mark, ...words].join(" ")
  }
  // The three states of a quote, told apart at a glance by the colour of a mark.
  const stock = (offer: Offer) => {
    if (!offer.available) return `🔴 ${copy.sold}`
    if (offer.price === null) return `⚪ ${copy.pending}`
    const count = stockCount(offer, book?.shops ?? {})
    return `🟢 ${count === undefined ? copy.available : `×${count}`}`
  }
  // Bold is kept for a price that can be bought: a sold-out one is only there to compare.
  // A quote without a price still fills the price column, so every line has the same four.
  const quote = (offer: Offer) =>
    [
      [
        shopLink(offer),
        condition(offer),
        offer.price === null
          ? NO_PRICE
          : offer.available
            ? `**${price(offer.price)}**`
            : price(offer.price),
        stock(offer),
      ].join(" · "),
      `-# ${copy.confirmed} ${time(offer)}`,
    ].join("\n")

  const printings = listedPrintings(view.printings)
  const otherPrintings = view.printings.filter((printing) => !printing.current)
  const summary = otherPrintings.slice(0, 8).map((printing) => {
    const other = book && lowestOffer(offersFor(printing.intId), "a", now, book.index)
    return `${truncate(escapeMarkdown(printingLabel(printing)), 100)} · ${other?.price == null ? copy.noLow : price(other.price)}`
  })
  if (view.printings.length > summary.length + 1)
    summary.push(strings.morePrintings(view.printings.length - summary.length - 1))

  const components: ActionRow[] = []
  if (controls && printings.length > 1)
    components.push({
      type: 1,
      components: [
        {
          type: 3,
          custom_id: to("print"),
          placeholder: strings.printings,
          options: printings.map((printing) => ({
            label: printingLabel(printing),
            value: String(printing.intId),
            ...(printing.current ? { default: true } : {}),
          })),
        },
      ],
    })
  // What is about the reply as a whole sits under the container, as on a card reply and in
  // its order: the link to the site, the way to the other reply (the card, where a card has
  // its prices), the image the other size, and the button that takes the controls away.
  const under: ActionRow["components"] = []
  if (controls) {
    if (options.siteUrl !== undefined)
      under.push({
        type: 2,
        style: 5,
        label: copy.trend,
        url: `${options.siteUrl}${view.sitePath}`,
      })
    under.push({ type: 2, style: 2, label: strings.viewCard, custom_id: to("card") })
    if (options.image)
      under.push(imageSizeButton(lang, imageSize, (size) => to("image", { imageSize: size })))
    under.push(closeButton(lang, to("close")))
  }
  const outside: ActionRow[] = under.length > 0 ? [{ type: 1, components: under }] : []
  // The other way to order the quotes, when there is more than one to order. It goes right
  // after the last of them.
  const sortRow: ActionRow | undefined =
    controls && offers.length > 1
      ? {
          type: 1,
          components: [
            {
              type: 2,
              style: 2,
              label: sort === "price" ? copy.sortByShop : copy.sortByPrice,
              custom_id: to("show", {
                sort: sort === "price" ? "shop" : "price",
              }),
            },
          ],
        }
      : undefined

  const imageName = `${String(view.state.intId)}.webp`
  const title = truncate(view.name, 256)
  // Keep the printed name copyable for searches in the original language.
  const cardTitle = [
    `## ${escapeLabel(clean(title, 256))}`,
    ...(view.originalName === undefined
      ? []
      : [`-# ${escapeMarkdown(truncate(view.originalName, 256))}`]),
  ].join("\n")
  const printing = `${escapeMarkdown(printingLabel(view))} · ${strings.region[view.region]}`
  const overview = [
    ...(options.note === undefined ? [] : [options.note]),
    printing,
    ...(!book || offers.length === 0
      ? [book ? copy.noOffers : copy.unavailable]
      : [
          best?.price == null
            ? `**${copy.lowest}** · ${copy.noLow}`
            : `**${copy.lowest} ${price(best.price)}** · ${escapeLabel(shopName(best))}`,
          `-# ${copy.basis}`,
          ...(offers.some((offer) => offerStale(offer, now, book.index))
            ? [`-# ${copy.staleReason}`]
            : []),
        ]),
    `-# ${[
      copy.units,
      // A preview stays as it was drawn, so when its quotes were read is a time Discord keeps
      // counting from for whoever looks: "5 minutes ago", then "3 days ago".
      ...(live ? [`${copy.asOf} <t:${String(Math.floor(live.checkedAt / 1000))}:R>`] : []),
      ...(live && live.book.index.catalog_data_version !== view.dataVersion
        ? [strings.data(view.dataVersion)]
        : []),
    ].join(" · ")}`,
  ].join("\n")
  const otherPrices =
    book && summary.length ? `**${copy.otherPrintings}**\n${summary.join("\n")}` : ""
  const variantHeading = `**${copy.otherVariants}**`
  const moreText = `-# ${copy.moreOffers}`
  // Every quote is listed while Discord's limit over all texts allows; the rest is left to
  // the card page. The lowest price is what the overview names, so its room is set aside
  // before any other quote takes it.
  let remaining =
    TEXT_LIMIT -
    cardTitle.length -
    overview.length -
    otherPrices.length -
    variantHeading.length -
    moreText.length -
    1
  let omitted = false
  if (best) remaining -= quote(best).length + 1 + GAP_COST
  // A group is one text: a shop's quotes, or those of one tier when the cheapest come first.
  // The first quote of a later group also pays for the gap before it, in case the gap has to
  // be a line of text.
  const shopNames = (options.shopOrder ?? []).map(shopKey)
  const shopRank = (shop: string) => {
    const at = shopNames.findIndex(
      (name) =>
        name === shopKey(shop) || name === shopKey(shopEntry(book?.shops ?? {}, shop)?.name ?? ""),
    )
    return at === -1 ? shopNames.length : at
  }
  const texts = (rows: readonly Offer[]) => {
    const shown: string[] = []
    for (const group of sort === "price" ? groupsByPrice(rows) : groupsByShop(rows, shopRank)) {
      const lines: string[] = []
      for (const offer of group.offers) {
        const row = quote(offer)
        if (offer !== best) {
          const cost = row.length + 1 + (lines.length === 0 && shown.length > 0 ? GAP_COST : 0)
          if (cost > remaining) {
            omitted = true
            continue
          }
          remaining -= cost
        }
        lines.push(row)
      }
      if (lines.length > 0) shown.push(lines.join("\n"))
    }
    return shown
  }
  const regularGroups = texts(offers.filter((offer) => offer.variant === ""))
  const variantGroups = texts(offers.filter((offer) => offer.variant !== "")).map((text, index) =>
    index === 0 ? `${variantHeading}\n${text}` : text,
  )
  // Between groups goes the smallest gap Discord has, a separator without a line. Each is a
  // component, though, and a message holds 40: where they would be too many, the gap is a small
  // empty line inside one text instead.
  const draw = (apart: boolean): PriceReply => {
    const quotes = (groups: readonly string[]): ContainerChild[] =>
      apart
        ? groups.flatMap((content, index): ContainerChild[] => [
            ...(index > 0 ? [{ type: 14, divider: false, spacing: 1 } as const] : []),
            { type: 10, content },
          ])
        : [{ type: 10, content: groups.join(`\n${GAP_LINE}\n`) }]
    const children: ContainerChild[] = options.image
      ? pictured(cardTitle, overview, { name: imageName, alt: title }, imageSize)
      : [
          { type: 10, content: cardTitle },
          { type: 10, content: overview },
        ]
    if (regularGroups.length > 0) children.push({ type: 14 }, ...quotes(regularGroups))
    if (variantGroups.length > 0) children.push({ type: 14 }, ...quotes(variantGroups))
    if (omitted) children.push({ type: 10, content: moreText })
    if (sortRow) children.push(sortRow)
    if (otherPrices) children.push({ type: 14 }, { type: 10, content: otherPrices })
    return {
      container: {
        type: 17,
        accent_color: CLASS_COLOR[view.designClass],
        components: children,
      },
      ...(outside.length > 0 ? { outside } : {}),
      components,
      allowed_mentions: { parse: [] },
      ...(options.image ? { image: { name: imageName, path: view.imagePath } } : {}),
    }
  }
  const apart = draw(true)
  return componentsOf({ components: replyLayout(apart) }).length <= COMPONENT_LIMIT
    ? apart
    : draw(false)
}
