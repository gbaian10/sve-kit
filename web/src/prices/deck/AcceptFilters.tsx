import { RotateCcw, Sparkles } from "lucide-react"
import type { ReactNode } from "react"

import { prBadgeVisual, rarityBadgeVisual } from "../../components/search/rarityVisuals"
import { Button } from "../../components/ui/Button"
import { cn } from "../../components/ui/cn"
import { Segmented } from "../../components/ui/Segmented"
import { PREMIUM_RARITY, UNRATED_RARITY } from "../../domain/rarityFilter"
import { conditionClass } from "../condition-colors"
import { conditionLabel, usePriceCopy } from "../copy"
import { ShopChip, ToggleChip } from "./chips"
import { type DeckPriceCopy, fill, useDeckPriceCopy } from "./copy"
import { excludedAfter, type FilterOption, filterSummary } from "./filters"
import { type DeckPricePrefs, resetDeckPriceFilters, setDeckPricePrefs } from "./prefs"

function summaryText(
  options: readonly FilterOption[],
  selected: ReadonlySet<string>,
  copy: DeckPriceCopy,
  allWord: string,
): string {
  const summary = filterSummary(options, selected)
  switch (summary.kind) {
    case "all":
      return allWord
    case "none":
      return copy.noneSelected
    case "range":
      return summary.from + "～" + summary.to
    case "list":
      return summary.labels.join("・")
  }
}

function Group({
  title,
  summary,
  onAll,
  onNone,
  grid = false,
  children,
}: {
  readonly title: string
  readonly summary: string
  readonly onAll: () => void
  readonly onNone: () => void
  readonly grid?: boolean
  readonly children: ReactNode
}) {
  const copy = useDeckPriceCopy()
  return (
    <div
      role="group"
      aria-label={title}
      className="flex flex-col gap-2 border-t border-border px-3 py-3"
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="text-13 font-semibold">{title}</span>
        <span className="min-w-0 flex-1 truncate text-12 text-text-3">{summary}</span>
        <span className="flex gap-1">
          <Button size="sm" variant="ghost" onClick={onAll}>
            {copy.selectAll}
          </Button>
          <Button size="sm" variant="ghost" onClick={onNone}>
            {copy.selectNone}
          </Button>
        </span>
      </div>
      <div
        className={
          grid
            ? "grid grid-cols-2 gap-x-2 gap-y-3 md:grid-cols-4"
            : "flex flex-wrap gap-x-2 gap-y-3"
        }
      >
        {children}
      </div>
    </div>
  )
}

const toggle = (set: ReadonlySet<string>, id: string) => {
  const next = new Set(set)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  return next
}

export function AcceptFilters({
  prefs,
  conditions,
  rarities,
  shops,
  acceptedConditions,
  acceptedRarities,
  acceptedShops,
  shopName,
}: {
  readonly prefs: DeckPricePrefs
  readonly conditions: readonly string[]
  readonly rarities: readonly string[]
  readonly shops: readonly string[]
  readonly acceptedConditions: ReadonlySet<string>
  readonly acceptedRarities: ReadonlySet<string>
  readonly acceptedShops: ReadonlySet<string>
  readonly shopName: (id: string) => string
}) {
  const copy = useDeckPriceCopy()
  const { t: priceText } = usePriceCopy()
  const conditionOptions = conditions.map((id) => ({
    id,
    label: id === "graded" ? copy.graded : conditionLabel(id, priceText),
  }))
  const rarityLabel = (id: string) =>
    id === PREMIUM_RARITY ? copy.premium : id === UNRATED_RARITY ? copy.unrated : id.toUpperCase()
  const rarityOptions = rarities.map((id) => ({ id, label: rarityLabel(id) }))
  const shopOptions = shops.map((id) => ({ id, label: shopName(id) }))
  const setConditions = (next: ReadonlySet<string>) => {
    setDeckPricePrefs({
      conditions: [
        ...prefs.conditions.filter((id) => !conditions.includes(id)),
        ...conditions.filter((id) => next.has(id)),
      ],
    })
  }
  const setRarities = (next: ReadonlySet<string>) => {
    setDeckPricePrefs({ excludedRarities: excludedAfter(prefs.excludedRarities, rarities, next) })
  }
  const setShops = (next: ReadonlySet<string>) => {
    setDeckPricePrefs({ excludedShops: excludedAfter(prefs.excludedShops, shops, next) })
  }
  const muted = "border-border bg-surface-2 text-text-3 grayscale opacity-60"

  return (
    <section
      aria-labelledby="deck-price-accept"
      className="rounded-card border border-border bg-surface-1 print:hidden"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-2">
        <h2 id="deck-price-accept" className="text-14 font-semibold">
          {copy.accept}
        </h2>
        <Button size="sm" variant="ghost" onClick={resetDeckPriceFilters}>
          <RotateCcw aria-hidden="true" className="size-4" />
          {copy.resetFilters}
        </Button>
      </div>

      <Group
        title={copy.conditions}
        summary={summaryText(conditionOptions, acceptedConditions, copy, copy.all)}
        onAll={() => {
          setConditions(new Set(conditions))
        }}
        onNone={() => {
          setConditions(new Set())
        }}
      >
        {conditionOptions.map((option) => {
          const pressed = acceptedConditions.has(option.id)
          return (
            <ToggleChip
              key={option.id}
              pressed={pressed}
              label={option.label}
              onToggle={() => {
                setConditions(toggle(acceptedConditions, option.id))
              }}
              className={pressed ? cn("border-transparent", conditionClass(option.id)) : muted}
            >
              {option.label}
            </ToggleChip>
          )
        })}
      </Group>

      <Group
        title={copy.rarities}
        summary={summaryText(rarityOptions, acceptedRarities, copy, copy.all)}
        onAll={() => {
          setRarities(new Set(rarities))
        }}
        onNone={() => {
          setRarities(new Set())
        }}
      >
        {rarityOptions.map((option) => {
          const pressed = acceptedRarities.has(option.id)
          const badge =
            option.id === "pr"
              ? prBadgeVisual()
              : option.id === PREMIUM_RARITY || option.id === UNRATED_RARITY
                ? undefined
                : rarityBadgeVisual({ rarityCode: option.id, region: "jp" })
          return (
            <ToggleChip
              key={option.id}
              pressed={pressed}
              label={option.label}
              onToggle={() => {
                setRarities(toggle(acceptedRarities, option.id))
              }}
              className={cn(
                pressed
                  ? "border-text-1 bg-surface-1 text-text-1"
                  : "border-border bg-surface-2 text-text-3 opacity-50 grayscale",
                badge !== undefined && "px-2",
              )}
            >
              {option.id === PREMIUM_RARITY && (
                <Sparkles aria-hidden="true" className="size-3.5 shrink-0" />
              )}
              {badge ?? option.label}
            </ToggleChip>
          )
        })}
      </Group>

      <Group
        title={copy.shops}
        summary={
          acceptedShops.size === shops.length
            ? copy.all
            : fill("{count}/{total}", { count: acceptedShops.size, total: shops.length })
        }
        onAll={() => {
          setShops(new Set(shops))
        }}
        onNone={() => {
          setShops(new Set())
        }}
        grid
      >
        {shopOptions.map((option) => (
          <ShopChip
            key={option.id}
            pressed={acceptedShops.has(option.id)}
            label={option.label}
            onToggle={() => {
              setShops(toggle(acceptedShops, option.id))
            }}
          />
        ))}
      </Group>

      <ShippingInputs prefs={prefs} shops={shops} shopName={shopName} />

      <div className="flex flex-col gap-2 border-t border-border px-3 py-3">
        <span className="text-13 font-semibold">{copy.outsideRarity}</span>
        <Segmented
          size="sm"
          label={copy.outsideRarity}
          className="self-start"
          value={prefs.outsideRarity}
          options={[
            { value: "missing", label: copy.outsideMissing },
            { value: "replace", label: copy.outsideReplace },
          ]}
          onChange={(outsideRarity) => {
            setDeckPricePrefs({ outsideRarity })
          }}
        />
      </div>
    </section>
  )
}

function ShippingInputs({
  prefs,
  shops,
  shopName,
}: {
  readonly prefs: DeckPricePrefs
  readonly shops: readonly string[]
  readonly shopName: (id: string) => string
}) {
  const copy = useDeckPriceCopy()
  return (
    <div
      role="group"
      aria-label={copy.shipping}
      className="flex flex-col gap-2 border-t border-border px-3 py-3"
    >
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="text-13 font-semibold">{copy.shipping}</span>
        <span className="text-12 text-text-3">{copy.shippingHint}</span>
      </div>
      <div className="grid grid-cols-2 gap-x-4 gap-y-2 md:grid-cols-4">
        {shops.map((id) => (
          <label key={id} className="flex items-center gap-2 text-13">
            <span className="min-w-0 flex-1 truncate">{shopName(id)}</span>
            <input
              type="number"
              inputMode="numeric"
              min={0}
              step={10}
              placeholder="0"
              aria-label={fill(copy.shippingFor, { shop: shopName(id) })}
              value={prefs.shipping[id] ?? ""}
              onChange={(event) => {
                const value = Math.round(Number(event.target.value))
                const { [id]: _old, ...rest } = prefs.shipping
                setDeckPricePrefs({
                  shipping:
                    Number.isSafeInteger(value) && value > 0 ? { ...rest, [id]: value } : rest,
                })
              }}
              className="h-8 w-20 rounded-control border border-border bg-surface-1 px-2 text-right text-13 tabular-nums"
            />
          </label>
        ))}
      </div>
    </div>
  )
}
