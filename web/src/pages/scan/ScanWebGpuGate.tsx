import { type ReactNode, useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import { Notice } from "../../components/ui/Notice"
import { knownScanWebGpuSupport, scanWebGpuSupport } from "./webgpu-support"

/**
 * Shows the page only where WebGPU works. Until the first check answers, and when it says no, the
 * page's own frame holds a status in its place, so the layout does not jump when the page appears.
 */
export function ScanWebGpuGate({
  children,
  frame,
}: {
  readonly children: ReactNode
  readonly frame: (status: ReactNode) => ReactNode
}) {
  const { t } = useTranslation()
  const [available, setAvailable] = useState(knownScanWebGpuSupport)

  useEffect(() => {
    if (available !== undefined) return
    let active = true
    void scanWebGpuSupport().then((supported) => {
      if (active) setAvailable(supported)
    })
    return () => {
      active = false
    }
  }, [available])

  if (available) return children
  return frame(
    <div role="status">
      {available === undefined ? (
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
    </div>,
  )
}
