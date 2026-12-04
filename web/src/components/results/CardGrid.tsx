import "./results.css"

import { memo, type MouseEvent, type ReactNode } from "react"
import { useNavigate } from "react-router"

import type { CardSummary, ImageIndex } from "../../data"
import { copyLimit } from "../../domain/copyLimit"
import type { DisplayedName } from "../../domain/nameDisplay"
import { CardImage } from "../card/CardImage"
import { EngineUnsupportedBadge } from "../card/EngineUnsupportedBadge"
import { listedCardNo } from "../card/listedCardNo"
import { RestrictionBadge } from "../card/RestrictionBadge"
import { UnlistedBadge } from "../card/UnlistedBadge"
import { Badge } from "../ui/Badge"
import { cn } from "../ui/cn"
import { sameCardImage } from "./image-props"
import { type ResultLabels, useResultLabels } from "./labels"
import { activateCell, type OpenOutcome } from "./plain-click"

export interface GridCell {
  readonly key: string
  readonly summary: CardSummary
  readonly name: DisplayedName
  readonly to: string
  readonly state: unknown
}

export interface CardGridProps {
  readonly cells: readonly GridCell[]
  readonly images: ImageIndex | undefined
  /** Called before the router navigates, so the list can record its anchor or open the card in place. */
  readonly onOpen: (cell: GridCell, event: MouseEvent<HTMLAnchorElement>) => OpenOutcome | undefined
  /** Cell to highlight briefly after returning from a card. */
  readonly anchor?: string
  /** Cell whose card is open beside or over the results. */
  readonly selected?: string
  /** Deck builder: a control under each cell (the "− n ＋" stepper); nothing on the cards page. */
  readonly renderAction?: (cell: GridCell) => ReactNode
  /** Deck builder: badges drawn over the image (copies in the deck, limits). */
  readonly renderOverlay?: (cell: GridCell) => ReactNode
}

// Design: 2 columns under 600, 4 up to 999, 5–6 on desktop. Each cell is the image, then one
// truncated 13px name line 6px under it ("both" adds the translation in small type), then the rarity
// and copy limit in small type. Rows sit 24px apart, four times that distance, so a caption reads
// as belonging to the image above it rather than to the next row's.

function CardCell({
  cell,
  images,
  onOpen,
  highlighted,
  selected,
  labels,
  renderAction,
  renderOverlay,
}: {
  readonly cell: GridCell
  readonly images: ImageIndex | undefined
  readonly onOpen: CardGridProps["onOpen"]
  readonly highlighted: boolean
  readonly selected: boolean
  readonly labels: ResultLabels
  readonly renderAction?: CardGridProps["renderAction"]
  readonly renderOverlay?: CardGridProps["renderOverlay"]
}) {
  const navigate = useNavigate()
  const rarity = cell.summary.rarity
  const rarityLabel =
    Object.entries(rarity?.translations ?? {}).find(([lang]) => lang === labels.language)?.[1] ??
    rarity?.original.text ??
    ""
  const restricted = copyLimit(cell.summary.restrictions) !== undefined
  const overlay = renderOverlay?.(cell)
  const action = renderAction?.(cell)
  const link = (
    <a
      href={cell.to}
      data-result-key={cell.key}
      aria-current={selected ? "true" : undefined}
      onClick={(event) => {
        activateCell(event, cell, onOpen, navigate)
      }}
      className={cn(
        "flex flex-col gap-1.5 rounded-card text-text-1 hover:opacity-90",
        highlighted && "ring-2 ring-text-1 ring-offset-2 ring-offset-bg",
        selected && "ring-2 ring-accent ring-offset-2 ring-offset-bg",
      )}
    >
      <span className="relative block">
        <CardImage
          summary={cell.summary}
          name={cell.name.primary}
          images={images}
          alt="redundant"
          size="large"
          priority={images?.priority?.(cell.summary.printingId, cell.summary.faceId)}
          className="w-full"
          translate={labels.t}
        />
        {overlay}
      </span>
      <span className="flex min-w-0 flex-col leading-tight">
        {/* The name comes first so it reads as the caption of its own image, not of the next row's. */}
        <span className="flex items-baseline gap-2">
          <span
            lang={cell.name.primary.lang}
            className="min-w-0 flex-1 truncate text-13 font-medium"
          >
            {cell.name.primary.text}
          </span>
          <span className="shrink-0 text-11 whitespace-nowrap text-text-3 tabular-nums">
            {listedCardNo(cell.summary)}
          </span>
        </span>
        {cell.name.secondary && (
          <span lang={cell.name.secondary.lang} className="truncate text-11 text-text-3">
            {cell.name.secondary.text}
          </span>
        )}
        {/* Leaders and tokens have neither a rarity nor a limit: no row, so no gap under the name. */}
        {(rarityLabel !== "" || restricted) && (
          <span
            data-cell-meta=""
            className="mt-0.5 flex items-center justify-between gap-1 text-11 font-semibold text-text-3"
          >
            <span className="truncate">{rarityLabel}</span>
            <RestrictionBadge restrictions={cell.summary.restrictions} />
          </span>
        )}
        {cell.summary.unlisted && <UnlistedBadge className="mt-1 self-start" />}
        {cell.summary.engineUnsupported && <EngineUnsupportedBadge className="mt-1 self-start" />}
        {cell.summary.wordingPending && (
          <Badge className="mt-1 self-start">{labels.wordingPending}</Badge>
        )}
      </span>
    </a>
  )
  // The control is a sibling of the link, never inside it: buttons must not nest in an anchor.
  // Captions in one row differ in height, so the controls line up along the bottom of the row.
  return action ? (
    <div className="flex h-full flex-col justify-between gap-1.5">
      {link}
      {action}
    </div>
  ) : (
    link
  )
}

const MemoCardCell = memo(
  CardCell,
  (before, after) =>
    before.cell === after.cell &&
    before.onOpen === after.onOpen &&
    before.highlighted === after.highlighted &&
    before.selected === after.selected &&
    before.labels === after.labels &&
    before.renderAction === after.renderAction &&
    before.renderOverlay === after.renderOverlay &&
    sameCardImage(
      before.images,
      after.images,
      after.cell.summary.printingId,
      after.cell.summary.faceId,
    ),
)

export function CardGrid({
  cells,
  images,
  onOpen,
  anchor,
  selected,
  renderAction,
  renderOverlay,
}: CardGridProps) {
  const labels = useResultLabels()
  return (
    // One column count drives both the grid and the off-screen height estimate in results.css. The
    // count follows the width the grid gets (the card drawer narrows it), not the viewport: 2 on
    // phones, 4 from 600 wide, 5 on desktop, 6 from 1440.
    <div className="@container">
      <ul
        data-view="grid"
        className="grid grid-cols-[repeat(var(--result-columns),minmax(0,1fr))] gap-x-3 gap-y-6 [--result-columns:2] @min-[520px]:[--result-columns:4] @min-[840px]:[--result-columns:5] @min-[1100px]:[--result-columns:6] @min-[1350px]:[--result-columns:7] @min-[1600px]:[--result-columns:8]"
      >
        {cells.map((cell) => (
          <li key={cell.key} className="min-w-0">
            <MemoCardCell
              cell={cell}
              images={images}
              onOpen={onOpen}
              highlighted={anchor === cell.key}
              selected={selected === cell.key}
              labels={labels}
              renderAction={renderAction}
              renderOverlay={renderOverlay}
            />
          </li>
        ))}
      </ul>
    </div>
  )
}
