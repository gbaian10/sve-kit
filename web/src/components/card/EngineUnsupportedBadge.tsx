import { CircleAlert } from "lucide-react"
import { useTranslation } from "react-i18next"

import { Badge } from "../ui/Badge"

export function EngineUnsupportedBadge({
  className = "",
  compact = false,
}: {
  readonly className?: string
  readonly compact?: boolean
}) {
  const { t } = useTranslation()
  const label = t("cardPage.engineUnsupported")
  if (compact)
    return (
      <Badge tone="warning" className={className}>
        <span title={label}>
          <CircleAlert aria-hidden="true" className="size-3.5" />
          <span className="sr-only">{label}</span>
        </span>
      </Badge>
    )
  return (
    <Badge tone="warning" className={className}>
      {label}
    </Badge>
  )
}
