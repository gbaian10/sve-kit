import { type ReactNode, useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import { Notice } from "../../components/ui/Notice"
import { ScanModeTabs } from "./scan-shared"

async function webgpuAvailable(): Promise<boolean> {
  try {
    if (!("gpu" in navigator)) return false
    return (await navigator.gpu.requestAdapter()) !== null
  } catch {
    return false
  }
}

export function ScanWebGpuGate({
  children,
  mode,
}: {
  readonly children: ReactNode
  readonly mode: "single" | "deck" | "models"
}) {
  const { t } = useTranslation()
  const [available, setAvailable] = useState<boolean | null>(null)

  useEffect(() => {
    let active = true
    void webgpuAvailable().then((supported) => {
      if (active) setAvailable(supported)
    })
    return () => {
      active = false
    }
  }, [])

  if (available) return children
  return (
    <div className="mx-auto flex w-full max-w-2xl flex-col gap-4 pt-4 pb-6">
      <h1 className={mode === "models" ? "text-24 font-bold" : "sr-only"}>
        {t(mode === "models" ? "scan.models.title" : `scan.${mode}.heading`)}
      </h1>
      {mode !== "models" && <ScanModeTabs mode={mode} />}
      <div role="status">
        {available === null ? (
          <p className="text-13 text-text-2">{t("scan.engine.checking")}</p>
        ) : (
          <Notice
            tone="warning"
            actions={
              <Link
                to="/cards"
                className="rounded-button px-3 py-2 font-semibold text-accent hover:bg-accent-soft"
              >
                {t("scan.engine.searchCards")}
              </Link>
            }
          >
            {t("scan.engine.unavailable")}
          </Notice>
        )}
      </div>
    </div>
  )
}
