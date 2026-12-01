import { useTranslation } from "react-i18next"

import type { UiLanguage } from "../i18n"
import { isUiLanguage } from "../i18n/languages"

const en = {
  title: "Card prices",
  lowest: "Lowest in stock",
  expand: "Show details",
  collapse: "Hide details",
  noData: "No price data",
  noOffer: "No current in-stock price",
  loading: "Loading prices…",
  interrupted: "Price updates interrupted",
  unavailable: "Prices are temporarily unavailable",
  retry: "Retry",
  catalog: "Prices matched against card catalog {version}",
  conditions: "Condition",
  range: "History range",
  days: "{days} days",
  history: "Price history",
  timezone: "Japan time",
  currency: "JPY",
  missingHistory: "No price history",
  shop: "Shop",
  shopCondition: "Shop condition",
  stock: "Stock",
  price: "Price",
  confirmed: "Last confirmed",
  confirmedAgo: "Confirmed {ago}",
  justConfirmed: "Just confirmed",
  stale: "May be out of date",
  paused: "Updates paused",
  inStock: "In stock",
  soldOut: "Sold out",
  pricePending: "Price pending",
  visit: "Visit shop",
  other: "Other product variants",
  sealed: "Sealed",
  opened: "Opened",
  damaged: "Damaged",
  variantSeparator: ", ",
  graded: "Graded {grade}",
  unknown: "Unclassified",
  enable: "Show card prices",
  position: "Price section position",
  above: "Above the card name",
  afterLinks: "Below external links",
  reset: "Reset price settings",
} as const

type Copy = { readonly [Key in keyof typeof en]: string }

const copy: Readonly<Record<UiLanguage, Copy>> = {
  en,
  "zh-TW": {
    title: "卡店價格",
    lowest: "最低有貨價",
    expand: "展開明細",
    collapse: "收合明細",
    noData: "沒有價格資料",
    noOffer: "目前沒有可用的有貨價",
    loading: "載入價格中…",
    interrupted: "價格更新中斷",
    unavailable: "價格暫時無法更新",
    retry: "重試",
    catalog: "價格以卡表 {version} 版對照",
    conditions: "品相",
    range: "走勢區間",
    days: "{days} 天",
    history: "價格走勢",
    timezone: "日本時間",
    currency: "日圓",
    missingHistory: "沒有走勢資料",
    shop: "店家",
    shopCondition: "店家標示",
    stock: "庫存",
    price: "價格",
    confirmed: "最後確認",
    confirmedAgo: "{ago}確認",
    justConfirmed: "剛剛確認",
    stale: "可能過期",
    paused: "暫停更新",
    inStock: "有貨",
    soldOut: "售完",
    pricePending: "價格未定",
    visit: "前往店家",
    other: "其他型態",
    sealed: "未開封",
    opened: "已開封",
    damaged: "有瑕疵",
    variantSeparator: "、",
    graded: "鑑定 {grade}",
    unknown: "未分類",
    enable: "顯示卡店價格",
    position: "價格區塊位置",
    above: "卡名上方",
    afterLinks: "外部連結下方",
    reset: "重設價格設定",
  },
  ja: {
    title: "ショップ価格",
    lowest: "在庫あり最安値",
    expand: "詳細を表示",
    collapse: "詳細を閉じる",
    noData: "価格データなし",
    noOffer: "在庫のある有効な価格がありません",
    loading: "価格を読み込み中…",
    interrupted: "価格の更新が中断されました",
    unavailable: "現在、価格を更新できません",
    retry: "再試行",
    catalog: "価格はカードデータ {version} 版に対応",
    conditions: "状態",
    range: "集計期間",
    days: "{days} 日間",
    history: "価格推移",
    timezone: "日本時間",
    currency: "日本円",
    missingHistory: "価格推移データなし",
    shop: "ショップ",
    shopCondition: "ショップの状態表記",
    stock: "在庫",
    price: "価格",
    confirmed: "最終確認",
    confirmedAgo: "{ago}に確認",
    justConfirmed: "たった今確認",
    stale: "情報が古い可能性があります",
    paused: "更新停止中",
    inStock: "在庫あり",
    soldOut: "在庫なし",
    pricePending: "価格未定",
    visit: "ショップへ",
    other: "その他の商品形態",
    sealed: "未開封",
    opened: "開封済み",
    damaged: "キズあり",
    variantSeparator: "・",
    graded: "鑑定済み {grade}",
    unknown: "未分類",
    enable: "ショップ価格を表示",
    position: "価格欄の位置",
    above: "カード名の上",
    afterLinks: "外部リンクの下",
    reset: "価格設定をリセット",
  },
}

const yen = new Intl.NumberFormat("ja-JP", { style: "currency", currency: "JPY" })

export function usePriceCopy() {
  const i18nLanguage: unknown = useTranslation().i18n.resolvedLanguage
  const language = isUiLanguage(i18nLanguage) ? i18nLanguage : "ja"
  const t = copy[language]
  const relativeTime = new Intl.RelativeTimeFormat(language)
  const confirmed = new Intl.DateTimeFormat(language, {
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZone: "Asia/Tokyo",
  })
  return {
    t,
    yen: (value: number) => yen.format(value),
    confirmed: (value: string | null | undefined) => {
      const ms = Date.parse(value ?? "")
      return Number.isFinite(ms) ? confirmed.format(ms) : "—"
    },
    confirmedAgo: (value: string, now: number) => {
      const minutes = Math.floor((now - Date.parse(value)) / 60_000)
      if (minutes < 1) return t.justConfirmed
      const ago =
        minutes < 60
          ? relativeTime.format(-minutes, "minute")
          : relativeTime.format(-Math.floor(minutes / 60), "hour")
      return t.confirmedAgo.replace("{ago}", ago)
    },
  }
}

export function conditionLabel(condition: string, t: Copy): string {
  if (condition === "unknown") return t.unknown
  const [, company, grade] = condition.split(":")
  return company && grade
    ? t.graded.replace("{grade}", company.toUpperCase() + " " + grade)
    : condition.toUpperCase()
}

export function variantLabel(variant: string, t: Copy): string {
  return variant
    .split("+")
    .map((part) => (part === "sealed" || part === "opened" || part === "damaged" ? t[part] : part))
    .join(t.variantSeparator)
}
