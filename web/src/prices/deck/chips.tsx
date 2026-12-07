import type { ReactNode } from "react"

import { cn } from "../../components/ui/cn"

export function ToggleChip({
  pressed,
  label,
  onToggle,
  className,
  children,
}: {
  readonly pressed: boolean
  readonly label: string
  readonly onToggle: () => void
  readonly className: string
  readonly children: ReactNode
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      aria-label={label}
      title={label}
      onClick={onToggle}
      className={cn(
        "relative inline-flex h-8 max-w-full items-center gap-1 rounded-pill border px-3 text-13 font-semibold transition-[filter,opacity]",
        "before:absolute before:inset-x-0 before:-inset-y-1.5 before:content-['']",
        className,
      )}
    >
      {children}
    </button>
  )
}

export function ShopChip({
  pressed,
  label,
  onToggle,
}: {
  readonly pressed: boolean
  readonly label: string
  readonly onToggle: () => void
}) {
  return (
    <ToggleChip
      pressed={pressed}
      label={label}
      onToggle={onToggle}
      className={
        // Both states keep the same border and padding, so a chip never changes width.
        cn(
          "w-full justify-center",
          pressed
            ? "border-accent bg-accent-soft text-accent-text"
            : "border-border bg-transparent text-text-3",
        )
      }
    >
      <span className="truncate">{label}</span>
    </ToggleChip>
  )
}
