// The snapshot has no text_symbol rows yet; official stems connect JP alts, EN tokens and
// translated glossary labels. Parsing stays free of image imports so non-browser readers (the
// Discord bot) share it; `components/card/textSymbols` adds the icon files.
export type MarkerKind = "keyword" | "stat" | "class" | "cost"

interface Definition {
  readonly id: string
  readonly kind: Exclude<MarkerKind, "cost">
  /** JP alt text and zh-Hant label, both exactly as they appear inside the braces. */
  readonly spellings: readonly string[]
  /** EN file stems; the EN site names a few files differently from the JP site. */
  readonly stems: readonly string[]
}

const DEFINITIONS = [
  {
    id: "fanfare",
    kind: "keyword",
    spellings: ["ファンファーレ", "入場曲"],
    stems: ["icon_fanfare"],
  },
  {
    id: "lastword",
    kind: "keyword",
    spellings: ["ラストワード", "謝幕曲"],
    stems: ["icon_lastword"],
  },
  { id: "evolve", kind: "keyword", spellings: ["進化"], stems: ["icon_evolve"] },
  { id: "stand", kind: "keyword", spellings: ["起動"], stems: ["icon_stand"] },
  { id: "act", kind: "keyword", spellings: ["アクト", "橫置"], stems: ["icon_act"] },
  {
    id: "advancestand",
    kind: "keyword",
    spellings: ["アドバンス起動", "進階起動"],
    stems: ["icon_advancestand", "icon_adv"],
  },
  {
    id: "syokuzi",
    kind: "keyword",
    spellings: ["食事", "用餐"],
    stems: ["icon_syokuzi", "icon_carrot"],
  },
  { id: "ride", kind: "keyword", spellings: ["憑依"], stems: ["ride", "icon_ride"] },
  { id: "quick", kind: "keyword", spellings: ["クイック", "Quick"], stems: ["icon_quick"] },
  { id: "ub", kind: "keyword", spellings: ["UB"], stems: ["icon_UB"] },
  { id: "q", kind: "keyword", spellings: ["Q"], stems: ["icon_q"] },
  { id: "power", kind: "stat", spellings: ["攻撃力", "攻擊力"], stems: ["icon_power"] },
  { id: "hp", kind: "stat", spellings: ["体力", "生命值"], stems: ["icon_hp"] },
  { id: "royal", kind: "class", spellings: ["ロイヤル", "皇家護衛"], stems: ["icon_royal"] },
  { id: "dragon", kind: "class", spellings: ["ドラゴン", "龍族"], stems: ["icon_dragon"] },
  { id: "elf", kind: "class", spellings: ["エルフ", "精靈"], stems: ["icon_elf"] },
  { id: "witch", kind: "class", spellings: ["ウィッチ", "巫師"], stems: ["icon_witch"] },
  { id: "nightmare", kind: "class", spellings: ["ナイトメア", "夜魔"], stems: ["icon_nightmare"] },
  { id: "neutral", kind: "class", spellings: ["ニュートラル", "中立"], stems: ["icon_neutral"] },
  { id: "bishop", kind: "class", spellings: ["ビショップ", "主教"], stems: ["icon_bishop"] },
] as const satisfies readonly Definition[]

export type NamedMarkerId = (typeof DEFINITIONS)[number]["id"]

/** What a marker stands for; a cost keeps its number (`NaN` for X) instead of an id per value. */
export type TextMarker =
  | { readonly kind: Exclude<MarkerKind, "cost">; readonly id: NamedMarkerId }
  | { readonly kind: "cost"; readonly cost: number }

const BY_SPELLING = new Map<string, TextMarker>(
  DEFINITIONS.flatMap((d) => d.spellings.map((s) => [s, { kind: d.kind, id: d.id }] as const)),
)
const BY_STEM = new Map<string, TextMarker>(
  DEFINITIONS.flatMap((d) => d.stems.map((s) => [s, { kind: d.kind, id: d.id }] as const)),
)
const COST_SPELLING = /^(?:コスト|消費)(\d{1,2}|X)$/
const COST_STEM = /^(?:icon_cost(\d{2})|COST (X))$/
const MARKER = /\{([^{}]*)\}|《([^《》]+)》/g

interface Span {
  /** UTF-16 offsets of the piece in the source text, so annotation ranges can be laid over it. */
  readonly start: number
  readonly end: number
}

interface MarkerPiece extends Span {
  readonly kind: "marker"
  readonly marker: TextMarker
  /** The text the marker stands for: what a copy of the text should contain. */
  readonly alt: string
  /** The alt without the EN site's square brackets, for a label beside or instead of the icon. */
  readonly label: string
}

export type TextPiece = (Span & { readonly kind: "text"; readonly text: string }) | MarkerPiece

function costMarker(value: string): TextMarker {
  return { kind: "cost", cost: value === "X" ? Number.NaN : Number(value) }
}

function resolve(inner: string): { readonly marker: TextMarker; readonly alt: string } | undefined {
  const bar = inner.indexOf("|")
  if (bar >= 0) {
    const stem = inner.slice(0, bar)
    const alt = inner.slice(bar + 1)
    const cost = COST_STEM.exec(stem)
    const marker = cost ? costMarker(cost[2] ?? String(Number(cost[1]))) : BY_STEM.get(stem)
    return marker && { marker, alt }
  }
  const spelling = inner.replace(/^《(.*)》$/u, "$1")
  const cost = COST_SPELLING.exec(spelling)
  const marker = cost ? costMarker(cost[1] ?? "") : BY_SPELLING.get(spelling)
  return marker && { marker, alt: inner }
}

/**
 * Splits card text into plain runs and the markers it recognizes. A marker `accepts` turns down
 * (the caller cannot draw it) stays inside the surrounding text, like an unknown one.
 */
export function markerPieces(
  text: string,
  accepts: (marker: TextMarker) => boolean = () => true,
): readonly TextPiece[] {
  const pieces: TextPiece[] = []
  let cursor = 0
  for (const match of text.matchAll(MARKER)) {
    const resolved = resolve(match[1] ?? match[2] ?? "")
    if (!resolved || !accepts(resolved.marker)) continue
    const end = match.index + match[0].length
    if (match.index > cursor)
      pieces.push({
        kind: "text",
        text: text.slice(cursor, match.index),
        start: cursor,
        end: match.index,
      })
    pieces.push({
      kind: "marker",
      marker: resolved.marker,
      alt: match[2] === undefined ? resolved.alt : match[0],
      label: resolved.alt.replace(/^\[(.*)\]$/, "$1"),
      start: match.index,
      end,
    })
    cursor = end
  }
  if (cursor < text.length)
    pieces.push({ kind: "text", text: text.slice(cursor), start: cursor, end: text.length })
  return pieces
}
