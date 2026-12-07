import type { ReactNode } from "react"

import { Segmented } from "../../components/ui/Segmented"
import { Switch } from "../../components/ui/Switch"
import type { PrintingPreset } from "./calc"
import { ShopChip } from "./chips"
import { fill, useDeckPriceCopy } from "./copy"
import { type DeckPricePrefs, type MaxShops, setDeckPricePrefs } from "./prefs"

const MAX_SHOPS: readonly MaxShops[] = ["1", "2", "3", "4"]

function Field({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="flex flex-col gap-2">
      <span className="text-13 font-semibold">{label}</span>
      <div className="flex flex-wrap items-center gap-2">{children}</div>
    </div>
  )
}

export function PricingControls({
  prefs,
  preset,
  onPreset,
  shops,
  chosen,
  onChosen,
  shopName,
  includeSide,
  onIncludeSide,
}: {
  readonly prefs: DeckPricePrefs
  readonly preset: PrintingPreset | "custom"
  readonly onPreset: (preset: PrintingPreset) => void
  readonly shops: readonly string[]
  readonly chosen: readonly string[]
  readonly onChosen: (shops: readonly string[]) => void
  readonly shopName: (id: string) => string
  readonly includeSide: boolean
  readonly onIncludeSide: (include: boolean) => void
}) {
  const copy = useDeckPriceCopy()
  return (
    <section
      aria-label={copy.mode}
      className="grid gap-4 rounded-card border border-border bg-surface-1 p-3 md:grid-cols-2 print:hidden"
    >
      <div className="flex flex-col gap-4">
        <Field label={copy.printings}>
          <Segmented
            size="sm"
            label={copy.printings}
            value={preset === "custom" ? null : preset}
            options={[
              { value: "code", label: copy.presetCode },
              { value: "budget", label: copy.presetBudget },
              { value: "premium", label: copy.presetPremium },
            ]}
            onChange={onPreset}
          />
          {preset === "custom" && <span className="text-12 text-text-3">{copy.custom}</span>}
        </Field>
        <div className="flex items-start gap-3 text-13">
          <Switch checked={includeSide} onChange={onIncludeSide} label={copy.includeSide} />
          <span className="flex flex-col">
            <span>{copy.includeSide}</span>
            <span className="text-12 text-text-3">{copy.includeSideHint}</span>
          </span>
        </div>
      </div>
      {/* The shop limit or the shops to buy from sit right under the pricing they belong to. */}
      <div className="flex flex-col gap-4">
        <Field label={copy.mode}>
          <Segmented
            size="sm"
            label={copy.mode}
            value={prefs.mode}
            options={[
              { value: "cheapest", label: copy.modeCheapest },
              { value: "chosen", label: copy.modeChosen },
            ]}
            onChange={(mode) => {
              setDeckPricePrefs({ mode })
            }}
          />
        </Field>
        {prefs.mode === "cheapest" ? (
          <Field label={copy.maxShops}>
            <Segmented
              size="sm"
              label={copy.maxShops}
              value={prefs.maxShops}
              options={MAX_SHOPS.map((value) => ({
                value,
                label: fill(copy.shopCount, { n: value }),
              }))}
              onChange={(maxShops) => {
                setDeckPricePrefs({ maxShops })
              }}
            />
          </Field>
        ) : (
          <div role="group" aria-label={copy.chosenShops} className="flex flex-col gap-2">
            <span className="text-13 font-semibold">{copy.chosenShops}</span>
            <div className="grid grid-cols-2 gap-2 md:grid-cols-4">
              {shops.map((id) => (
                <ShopChip
                  key={id}
                  pressed={chosen.includes(id)}
                  label={shopName(id)}
                  onToggle={() => {
                    onChosen(
                      chosen.includes(id) ? chosen.filter((shop) => shop !== id) : [...chosen, id],
                    )
                  }}
                />
              ))}
            </div>
          </div>
        )}
      </div>
    </section>
  )
}
