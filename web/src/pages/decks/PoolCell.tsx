import { Check, Crown } from "lucide-react"
import { useId } from "react"
import { useTranslation } from "react-i18next"

import type { GridCell } from "../../components/results/CardGrid"
import { cn } from "../../components/ui/cn"
import type { CardSummary } from "../../data"
import { displayName } from "../../domain/nameDisplay"
import { CountStepper } from "./CountStepper"
import { useDeckEditor } from "./deck-editor"

/**
 * What the deck builder adds over a pool card's image: the copies in the deck, and the side list
 * and leader marks, in the top-right corner (the cost sits top-left). Cards that cannot go into a
 * deck are dimmed; nothing covers the card otherwise.
 */
export function PoolCellOverlay({ cell }: { readonly cell: GridCell }) {
  const { t } = useTranslation()
  const status = useDeckEditor().statusOf(cell.summary.cardId)
  return (
    <>
      {status.placement === "none" && (
        <span aria-hidden="true" className="absolute inset-0 rounded-card bg-bg/40" />
      )}
      <span
        aria-hidden="true"
        className="absolute top-1.5 right-1.5 flex items-center gap-1 text-accent-ink"
      >
        {status.sideCount > 0 && (
          <span className="rounded-pill bg-surface-1/90 px-2 py-0.5 text-12 font-semibold text-text-1 ring-1 ring-border">
            {t("decks.cell.sideShort")}
          </span>
        )}
        {status.isLeader && (
          <span className="flex h-9 items-center gap-1 rounded-pill bg-accent px-2.5 text-14 font-bold shadow-md ring-2 ring-bg">
            <Crown className="size-4" />
            {t("decks.leader")}
          </span>
        )}
        {status.count > 0 && (
          <span className="flex h-9 min-w-9 items-center justify-center rounded-pill bg-accent px-2.5 text-18 leading-none font-extrabold tabular-nums shadow-md ring-2 ring-bg">
            {status.count}
          </span>
        )}
      </span>
    </>
  )
}

/** The stepper under a grid cell, or the compact one in a table or list row. */
export function PoolCellAction({
  cell,
  compact = false,
}: {
  readonly cell: GridCell
  readonly compact?: boolean
}) {
  return <PoolCardActions summary={cell.summary} stretch={!compact} />
}

export function PoolCardActions({
  summary,
  stretch = false,
}: {
  readonly summary: CardSummary
  readonly stretch?: boolean
}) {
  const { t } = useTranslation()
  const editor = useDeckEditor()
  const reasonId = useId()
  const status = editor.statusOf(summary.cardId)
  const printingId =
    editor.facts?.factsOf(summary.cardId)?.defaultPrintingId === summary.printingId
      ? undefined
      : summary.printingId
  const name = displayName(summary.name, editor.uiLanguage, editor.nameDisplay).primary.text
  const block = editor.addBlock(summary.cardId, printingId)
  return (
    <div className={cn("flex min-w-0 flex-col", stretch && "w-full")}>
      {status.placement === "leader" ? (
        <button
          type="button"
          aria-pressed={status.isLeader}
          aria-label={t("decks.cell.setLeaderNamed", { name })}
          disabled={block !== undefined && !status.isLeader}
          aria-describedby={block === undefined ? undefined : reasonId}
          onClick={() => {
            if (status.isLeader) editor.setLeader(null)
            else editor.add(summary.cardId, printingId)
          }}
          className={cn(
            "flex h-11 items-center justify-center gap-1 rounded-button border px-2 font-semibold disabled:text-text-3",
            stretch ? "w-full text-13" : "text-12",
            status.isLeader
              ? "border-accent bg-accent-soft text-accent-text"
              : "border-border bg-surface-1 text-text-1 hover:bg-surface-2",
          )}
        >
          {status.isLeader ? (
            <Check className="size-4" aria-hidden="true" />
          ) : (
            <Crown className="size-4" aria-hidden="true" />
          )}
          {status.isLeader ? t("decks.cell.isLeader") : t("decks.cell.setLeader")}
        </button>
      ) : status.placement !== "none" ? (
        <CountStepper
          count={status.count}
          limit={status.limit}
          sameNameCount={status.sameNameCount}
          addDisabled={block !== undefined}
          addDescription={block === undefined ? undefined : reasonId}
          name={name}
          stretch={stretch}
          onChange={(count) => {
            if (count > status.count) editor.add(summary.cardId, printingId)
            else editor.remove(summary.cardId)
          }}
        />
      ) : null}
      {block !== undefined && (
        <>
          <p id={reasonId} className="px-1 text-center text-11 leading-snug text-text-2">
            {editor.describeProblem(block, true)}
          </p>
          <button
            type="button"
            aria-label={t("decks.side.addNamed", { name })}
            className="min-h-11 self-center rounded-button px-2 text-12 font-semibold text-accent-text hover:bg-surface-2"
            onClick={() => {
              editor.addToSide(summary.cardId, printingId)
            }}
          >
            {t("decks.side.add")}
          </button>
        </>
      )}
    </div>
  )
}
