import { cardNoKey, cardNoLookupKey } from "../../../web/src/domain/cardNo"
import { normalizeText } from "../../../web/src/domain/normalize"
import type { Region, SearchEntry, TextLang } from "../../../web/src/domain/search"
import type { CardData } from "../data/load"
import { buildRecords, type CardRecords, type RegionSource } from "../search/records"

// A handful of real card names and numbers, shaped like the
// entries `catalogOf` yields: the JP catalog has Japanese and Traditional Chinese names, the EN
// catalog English names and EN card numbers.

interface TestCard {
  readonly id: string
  readonly ja: string
  readonly zh: string
  readonly en: string
  readonly jp: readonly string[]
  readonly enNos: readonly string[]
  readonly evolved?: boolean
}

export const CARDS: readonly TestCard[] = [
  {
    id: "goblin",
    ja: "ゴブリン",
    zh: "哥布林",
    en: "Goblin",
    jp: ["BP01-171"],
    enNos: ["BP01-171EN"],
  },
  {
    id: "goblin-evo",
    ja: "ゴブリン",
    zh: "哥布林",
    en: "Goblin",
    jp: ["BP01-172"],
    enNos: ["BP01-172EN"],
    evolved: true,
  },
  {
    id: "kiss",
    ja: "プリンセスキス",
    zh: "公主之吻",
    en: "Kiss of the Princess",
    jp: ["BP03-030", "BP03-031"],
    enNos: ["BP03-028EN"],
  },
  {
    id: "princess",
    ja: "ゴブリンプリンセス",
    zh: "哥布林公主",
    en: "Goblin Princess",
    jp: ["BP04-124"],
    enNos: ["BP04-124EN"],
  },
  {
    id: "princess-evo",
    ja: "ゴブリンプリンセス",
    zh: "哥布林公主",
    en: "Goblin Princess",
    jp: ["BP04-125"],
    enNos: ["BP04-125EN"],
    evolved: true,
  },
  {
    id: "king",
    ja: "ゴブリンキング",
    zh: "哥布林王",
    en: "Goblin King",
    jp: ["BP04-T02"],
    enNos: ["BP04-T02EN"],
  },
  {
    id: "queen",
    ja: "ゴブリンクイーン",
    zh: "哥布林女王",
    en: "Goblin Queen",
    jp: ["BP11-107"],
    enNos: ["BP11-107EN"],
  },
  {
    id: "emperor",
    ja: "ゴブリンエンペラー",
    zh: "哥布林帝王",
    en: "Goblin Emperor",
    jp: ["BP22-110"],
    enNos: ["BP22-110EN"],
  },
  {
    id: "sword",
    ja: "プリンセスソード",
    zh: "公主之劍",
    en: "Princess Sword",
    jp: ["CP04-PR16"],
    enNos: ["CP04-PR16EN"],
  },
  {
    id: "strike",
    ja: "プリンセスストライク",
    zh: "公主突襲",
    en: "Princess Strike",
    jp: ["CP04-036"],
    enNos: ["CP04-036EN"],
  },
  {
    id: "knight",
    ja: "プリンセスナイト",
    zh: "公主騎士",
    en: "Princess Knight",
    jp: ["PCS01-048"],
    enNos: ["CP04-113EN"],
  },
]

const SETS = new Set(["bp01", "bp03", "bp04", "bp11", "bp22", "cp04", "pcs01"])

function entry(card: TestCard, region: Region, order: number): SearchEntry {
  const name = (lang: TextLang, text: string) => ({ lang, text, normalized: normalizeText(text) })
  const numbers = region === "jp" ? card.jp : card.enNos
  const printings = numbers.map((cardNo) => ({
    id: `p:${cardNo}`,
    region,
    cardNo,
    lookupKey: cardNoLookupKey(cardNo, SETS),
    key: cardNoKey(cardNo, SETS),
    flat: normalizeText(cardNo),
  }))
  const first = printings[0]
  return {
    cardId: `c:${card.id}`,
    classCode: null,
    setId: "set",
    order,
    names:
      region === "jp"
        ? [name("ja", card.ja), name("zh-Hant", card.zh)]
        : [name("en", card.en), name("zh-Hant", card.zh)],
    aliases: [],
    printings,
    defaultPrinting: first ? { [region]: first.id } : {},
  }
}

function testSources(cards: readonly TestCard[] = CARDS): RegionSource[] {
  const evolved = new Set(cards.filter((card) => card.evolved).map((card) => `c:${card.id}`))
  return (["jp", "en"] as const).map((region) => ({
    region,
    entries: cards.map((card, order) => entry(card, region, order)),
    sets: SETS,
    isEvolved: (cardId: string) => evolved.has(cardId),
  }))
}

export function testRecords(cards: readonly TestCard[] = CARDS): CardRecords {
  return buildRecords(testSources(cards))
}

/**
 * The card data with one JP printing stripped of its card number, as a few promotional
 * printings are: they are listed without a number and carry no printed code either.
 */
export function withoutNumber(data: CardData, intId: number): CardData {
  const { catalog } = data.regions.jp
  const bare: typeof catalog = Object.create(catalog, {
    summary: {
      value: (id: string) => {
        const summary = catalog.summary(id)
        return summary?.intId === intId ? { ...summary, cardNo: "", printedCode: null } : summary
      },
    },
  }) as typeof catalog
  return { ...data, regions: { ...data.regions, jp: { ...data.regions.jp, catalog: bare } } }
}

/**
 * The card data with one card's English name also its name in `lang` on the JP printing: a
 * spelling that tells neither the language nor the printing.
 */
export function spelledAlike(
  data: CardData,
  cardId: string,
  lang: "ja" | "zh-Hant",
  first: Region = "jp",
): CardData {
  const { list, byId, sets } = data.records
  const english = byId.get(cardId)?.entries.en?.names.find((name) => name.lang === "en")
  if (!english) throw new Error(`${cardId} has no English name`)
  const shared = { ...english, lang }
  const records = buildRecords(
    (["jp", "en"] as const).map((region) => ({
      region,
      sets: sets[region],
      isEvolved: (id: string) => byId.get(id)?.evolved === true,
      entries: list.flatMap((record) => {
        const entry = record.entries[region]
        if (!entry) return []
        return region === "jp" && record.cardId === cardId
          ? {
              ...entry,
              names: entry.names.filter((name) => first === "en" || name.lang !== "en"),
              aliases: [...entry.aliases, shared],
            }
          : entry
      }),
    })),
  )
  return { ...data, records }
}
