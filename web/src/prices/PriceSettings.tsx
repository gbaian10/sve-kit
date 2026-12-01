import { useId } from "react"

import { Button } from "../components/ui/Button"
import { Segmented } from "../components/ui/Segmented"
import { SettingRow } from "../components/ui/SettingRow"
import { Switch } from "../components/ui/Switch"
import { shownShops } from "./compare"
import { usePriceCopy } from "./copy"
import { decodeShops } from "./data"
import { resetPricePrefs, setPricePrefs, usePricePrefs } from "./prefs"
import { resultOf, usePriceFiles } from "./usePriceFiles"
import { usePriceIndex } from "./usePriceIndex"

const ROW = "min-h-14 border-b border-border py-2"
const POSITIONS = ["afterLinks", "above"] as const

export function PriceSettings() {
  const prefs = usePricePrefs()
  const { t } = usePriceCopy()
  const id = useId()
  return (
    <section aria-labelledby={id} className="mt-6 rounded-block bg-surface-1 px-4">
      <h2 id={id} className="pt-3 text-13 font-semibold text-text-3">
        {t.title}
      </h2>
      <SettingRow label={t.enable} className={ROW}>
        <Switch
          label={t.enable}
          checked={prefs.enabled}
          onChange={(enabled) => {
            setPricePrefs({ enabled })
          }}
        />
      </SettingRow>
      <SettingRow label={t.position} className={ROW} stack>
        <Segmented
          size="sm"
          label={t.position}
          options={POSITIONS.map((value) => ({ value, label: t[value] }))}
          value={prefs.position}
          onChange={(position) => {
            setPricePrefs({ position })
          }}
        />
      </SettingRow>
      {prefs.enabled && <ShopSettings />}
      <div className="flex justify-end py-2">
        <Button size="sm" onClick={resetPricePrefs}>
          {t.reset}
        </Button>
      </div>
    </section>
  )
}

function ShopSettings() {
  const { t } = usePriceCopy()
  const { hiddenShops } = usePricePrefs()
  const status = usePriceIndex()
  const key = status.index?.shops
  const keys = key === undefined ? [] : [key]
  const resources = usePriceFiles(keys, keys)
  const shops = resultOf(resources.files, key, decodeShops)
  if (status.unavailable || shops.failed) {
    return (
      <div className="flex flex-wrap items-center gap-2 py-2">
        <p role="status" className="text-13 text-text-2">
          {t.unavailable}
        </p>
        <Button size="sm" onClick={status.unavailable ? status.retry : resources.retry}>
          {t.retry}
        </Button>
      </div>
    )
  }
  if (status.index === undefined || shops.value === undefined) {
    return (
      <p role="status" className="py-2 text-13 text-text-3">
        {t.loading}
      </p>
    )
  }
  const directory = shops.value
  return shownShops(status.index, directory).map((id) => {
    const shop = directory[id]
    return (
      shop && (
        <SettingRow key={id} label={shop.name} className={ROW}>
          <Switch
            label={shop.name}
            checked={!hiddenShops.includes(id)}
            onChange={(checked) => {
              setPricePrefs({
                hiddenShops: checked
                  ? hiddenShops.filter((shop) => shop !== id)
                  : [...hiddenShops, id],
              })
            }}
          />
        </SettingRow>
      )
    )
  })
}
