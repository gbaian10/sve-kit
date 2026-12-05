import iconAct from "../../assets/official/texticon/icon_act.png"
import iconAdvanceStand from "../../assets/official/texticon/icon_advancestand.png"
import iconBishop from "../../assets/official/texticon/icon_bishop.png"
import iconDragon from "../../assets/official/texticon/icon_dragon.png"
import iconElf from "../../assets/official/texticon/icon_elf.png"
import iconEvolve from "../../assets/official/texticon/icon_evolve.png"
import iconFanfare from "../../assets/official/texticon/icon_fanfare.png"
import iconLastword from "../../assets/official/texticon/icon_lastword.png"
import iconNeutral from "../../assets/official/texticon/icon_neutral.png"
import iconNightmare from "../../assets/official/texticon/icon_nightmare.png"
import iconQ from "../../assets/official/texticon/icon_q.png"
import iconQuick from "../../assets/official/texticon/icon_quick.png"
import iconRoyal from "../../assets/official/texticon/icon_royal.png"
import iconStand from "../../assets/official/texticon/icon_stand.png"
import iconSyokuzi from "../../assets/official/texticon/icon_syokuzi.png"
import iconUB from "../../assets/official/texticon/icon_UB.png"
import iconWitch from "../../assets/official/texticon/icon_witch.png"
import iconRide from "../../assets/official/texticon/ride.png"
import { type AnnotatedText as TextValue, type JsonObject, stringValue, textRuns } from "../../data"
import {
  type MarkerKind,
  markerPieces,
  type NamedMarkerId,
  type TextMarker,
} from "../../domain/textMarkers"
import { ATTACK_ICON, costIcon, costIconNeedsNumber, DEFENSE_ICON } from "./symbolIcons"

// Marker parsing lives in `domain/textMarkers`; this module only says which file draws each one.
interface TextSymbol {
  readonly icon: string
  readonly kind: MarkerKind
}

const ICONS: Record<NamedMarkerId, string> = {
  fanfare: iconFanfare,
  lastword: iconLastword,
  evolve: iconEvolve,
  stand: iconStand,
  act: iconAct,
  advancestand: iconAdvanceStand,
  syokuzi: iconSyokuzi,
  ride: iconRide,
  quick: iconQuick,
  ub: iconUB,
  q: iconQ,
  power: ATTACK_ICON,
  hp: DEFENSE_ICON,
  royal: iconRoyal,
  dragon: iconDragon,
  elf: iconElf,
  witch: iconWitch,
  nightmare: iconNightmare,
  neutral: iconNeutral,
  bishop: iconBishop,
}

interface Span {
  /** UTF-16 offsets of the piece in the source text, so annotation ranges can be laid over it. */
  readonly start: number
  readonly end: number
}

export interface SymbolPiece extends Span {
  readonly kind: "symbol"
  readonly symbol: TextSymbol
  /** The text the marker stands for: what a copy of the text should contain. */
  readonly alt: string
  /** The alt without the EN site's square brackets, for the optional label beside the icon. */
  readonly label: string
}

export type InlinePiece = (Span & { readonly kind: "text"; readonly text: string }) | SymbolPiece

function iconOf(marker: TextMarker): string | undefined {
  if (marker.kind !== "cost") return ICONS[marker.id]
  if (Number.isNaN(marker.cost)) return costIcon(Number.NaN)
  // The official crystals stop at 10; a higher number stays as text rather than show the wrong crystal.
  return costIconNeedsNumber(marker.cost) ? undefined : costIcon(marker.cost)
}

/** Splits card text into plain runs and the official icons its markers stand for. */
export function inlinePieces(text: string): readonly InlinePiece[] {
  return markerPieces(text, (marker) => iconOf(marker) !== undefined).map((piece) => {
    if (piece.kind === "text") return piece
    const { marker, ...rest } = piece
    return { ...rest, kind: "symbol", symbol: { icon: iconOf(marker) ?? "", kind: marker.kind } }
  })
}

interface Segment {
  readonly text: string
  readonly reference: JsonObject | null
  readonly bold: boolean
  readonly symbol?: SymbolPiece
}

// A marker may contain an annotation range; draw its icon once and preserve that explanation.
export function annotatedSegments(value: TextValue, annotationReady = true): readonly Segment[] {
  const text = stringValue(value.unit["text"])
  const runs = annotationReady ? textRuns(value) : [{ text }]
  let offset = 0
  const spans = runs.map((run) => {
    const start = offset
    offset += run.text.length
    return { start, end: offset, reference: run.reference ?? null, bold: run.bold === true }
  })
  const segments: Segment[] = []
  for (const piece of inlinePieces(text)) {
    if (piece.kind === "symbol") {
      const span = spans.find(
        (candidate) =>
          candidate.reference !== null &&
          candidate.start < piece.end &&
          candidate.end > piece.start,
      )
      segments.push({
        text: piece.alt,
        reference: span?.reference ?? null,
        bold: false,
        symbol: piece,
      })
      continue
    }
    for (const span of spans) {
      const start = Math.max(span.start, piece.start)
      const end = Math.min(span.end, piece.end)
      if (start < end)
        segments.push({ text: text.slice(start, end), reference: span.reference, bold: span.bold })
    }
  }
  return segments
}
