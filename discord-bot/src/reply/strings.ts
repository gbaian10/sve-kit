import type { TextLang } from "../../../web/src/domain/search"

// The bot's own wording, in the three interface languages (AGENTS.md, i18n). Card text and
// vocabulary labels come from the snapshot, never from here.

interface Strings {
  readonly maybe: (name: string) => string
  readonly notFound: (query: string) => string
  readonly choose: (query: string, total: number) => string
  readonly more: (rest: number) => string
  readonly ignored: (count: number) => string
  readonly cost: (cost: number) => string
  readonly noText: string
  readonly textUnavailable: string
  readonly machineTranslation: string
  readonly needsProofreading: string
  readonly reset: string
  /** Buttons that redraw the card with its image beside the name, or large under it. */
  readonly smallImage: string
  readonly largeImage: string
  readonly close: string
  readonly closeDenied: string
  /** Cards the card text mentions and the card's printings, named as the site's card page does. */
  readonly related: string
  readonly evolved: string
  readonly base: string
  readonly otherFace: string
  readonly openSite: string
  readonly viewPrices: string
  /** The button of a price preview that opens the card it prices. */
  readonly viewCard: string
  readonly seeAll: string
  readonly printings: string
  /** A label with how many it stands for: "Printings (3)". */
  readonly counted: (label: string, count: number) => string
  /** Said after the count when the select cannot hold every printing. */
  readonly printingsListed: (listed: number) => string
  readonly morePrintings: (rest: number) => string
  readonly region: Record<"jp" | "en", string>
  readonly data: (version: string) => string
  /** A control this version of the bot cannot read: the message is from an older one. */
  readonly botUpdated: string
  /** A control that reads fine but names a card the current snapshot no longer has. */
  readonly dataUpdated: string
  readonly failed: string
  readonly notOpen: string
  /** Stands where a card number would, for a printing without one; the site's words. */
  readonly noCardNo: string
}

export const LANGUAGE_BUTTONS: Record<
  TextLang,
  { readonly emoji: string; readonly label: string }
> = {
  ja: { emoji: "🇯🇵", label: "日本語" },
  en: { emoji: "🇺🇸", label: "English" },
  "zh-Hant": { emoji: "🇹🇼", label: "繁中" },
}

const STRINGS: Record<TextLang, Strings> = {
  "zh-Hant": {
    maybe: (name) => `可能是 **${name}**`,
    notFound: (query) => `找不到「${query}」`,
    choose: (query, total) => `「${query}」有 ${String(total)} 張符合，請選一張：`,
    more: (rest) => `還有 ${String(rest)} 筆，請再多打幾個字`,
    ignored: (count) => `一則訊息最多查 3 張，另外 ${String(count)} 個沒有處理`,
    cost: (cost) => `費用 ${String(cost)}`,
    noText: "（沒有卡文）",
    textUnavailable: "（卡文暫時讀不到）",
    machineTranslation: "機器譯文",
    needsProofreading: "待校對",
    reset: "重設",
    smallImage: "小圖",
    largeImage: "大圖",
    close: "隱藏操作列",
    closeDenied: "只有查詢的人可以隱藏操作列",
    related: "關聯卡牌",
    evolved: "進化後",
    base: "進化前",
    otherFace: "另一面",
    openSite: "在 svekit 開啟",
    viewPrices: "查看價格",
    viewCard: "查看卡片",
    seeAll: "在 svekit 看全部",
    printings: "版次",
    counted: (label, count) => `${label}（${String(count)}）`,
    printingsListed: (listed) => `選單列出 ${String(listed)} 個，其餘請到網站看`,
    morePrintings: (rest) => `還有 ${String(rest)} 個版次，請到網站看`,
    region: { jp: "日版", en: "英版" },
    data: (version) => `資料 ${version}`,
    botUpdated: "機器人已更新，請重新查詢",
    dataUpdated: "卡片資料已更新，請重新查詢",
    failed: "讀取卡片時發生錯誤，請稍後再試",
    notOpen: "這個機器人目前不開放使用",
    noCardNo: "無卡號",
  },
  ja: {
    maybe: (name) => `もしかして **${name}**`,
    notFound: (query) => `「${query}」は見つかりませんでした`,
    choose: (query, total) => `「${query}」に ${String(total)} 枚が該当します。選んでください：`,
    more: (rest) => `ほかに ${String(rest)} 件あります。もう少し入力してください`,
    ignored: (count) => `1 メッセージにつき 3 枚までです（${String(count)} 件は未処理）`,
    cost: (cost) => `コスト ${String(cost)}`,
    noText: "（テキストなし）",
    textUnavailable: "（テキストを読み込めませんでした）",
    machineTranslation: "機械訳",
    needsProofreading: "翻訳要校正",
    reset: "リセット",
    smallImage: "画像を小さく",
    largeImage: "画像を大きく",
    close: "操作バーを隠す",
    closeDenied: "操作バーを隠せるのは検索した人だけです",
    related: "関連カード",
    evolved: "進化後",
    base: "進化前",
    otherFace: "もう一方の面",
    openSite: "svekit で開く",
    viewPrices: "価格を見る",
    viewCard: "カードを見る",
    seeAll: "svekit ですべて見る",
    printings: "収録",
    counted: (label, count) => `${label}（${String(count)}）`,
    printingsListed: (listed) => `メニューは ${String(listed)} 件まで。残りはサイトで確認`,
    morePrintings: (rest) => `ほかに ${String(rest)} 種類あります（サイトで確認）`,
    region: { jp: "日本語版", en: "英語版" },
    data: (version) => `データ ${version}`,
    botUpdated: "ボットが更新されました。もう一度検索してください",
    dataUpdated: "カードデータが更新されました。もう一度検索してください",
    failed: "カードの読み込みに失敗しました。しばらくしてからお試しください",
    notOpen: "このボットは現在公開されていません",
    noCardNo: "番号なし",
  },
  en: {
    maybe: (name) => `Did you mean **${name}**?`,
    notFound: (query) => `No card found for "${query}"`,
    choose: (query, total) => `${String(total)} cards match "${query}". Pick one:`,
    more: (rest) => `${String(rest)} more — type a few more characters`,
    ignored: (count) => `Up to 3 cards per message; ${String(count)} more were skipped`,
    cost: (cost) => `Cost ${String(cost)}`,
    noText: "(No card text)",
    textUnavailable: "(Card text could not be loaded)",
    machineTranslation: "Machine translation",
    needsProofreading: "Translation awaiting proofreading",
    reset: "Reset",
    smallImage: "Small image",
    largeImage: "Large image",
    close: "Hide controls",
    closeDenied: "Only the person who asked can hide the controls",
    related: "Related cards",
    evolved: "Evolved",
    base: "Base",
    otherFace: "Other face",
    openSite: "Open in svekit",
    viewPrices: "View prices",
    viewCard: "View card",
    seeAll: "View all on svekit",
    printings: "Printings",
    counted: (label, count) => `${label} (${String(count)})`,
    printingsListed: (listed) => `the menu lists ${String(listed)}; the rest are on the site`,
    morePrintings: (rest) => `${String(rest)} more printings on the site`,
    region: { jp: "JP", en: "EN" },
    data: (version) => `Data ${version}`,
    botUpdated: "The bot has been updated. Please search again",
    dataUpdated: "The card data has been updated. Please search again",
    failed: "Could not load the card. Please try again later",
    notOpen: "This bot is not open for use at the moment",
    noCardNo: "No card number",
  },
}

export function stringsOf(lang: TextLang): Strings {
  return STRINGS[lang]
}
