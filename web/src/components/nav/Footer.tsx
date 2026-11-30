import { useTranslation } from "react-i18next"
import { Link } from "react-router"

import { formatDataVersion } from "../../domain/dataVersion"

// Every page ends with the unofficial notice (design §13); the data version is filled in once the
// snapshot loads.
export function Footer({ dataVersion }: { readonly dataVersion?: string | undefined }) {
  const { t } = useTranslation()
  return (
    <footer className="mx-auto w-full max-w-320 px-4 py-6 text-12 text-text-3 lg:px-6">
      <p className="text-pretty">{t("footer.unofficial")}</p>
      <p className="mt-1 text-pretty">{t("footer.sentryNotice")}</p>
      <p className="mt-1" title={dataVersion}>
        {dataVersion === undefined ? (
          t("footer.dataVersion", { version: t("footer.dataVersionUnknown") })
        ) : (
          // The same date as the settings page's About section, which explains it in full.
          <Link
            to="/settings#settings-about"
            className="underline-offset-2 hover:text-text-2 hover:underline"
          >
            {t("footer.dataVersion", { version: formatDataVersion(dataVersion) })}
          </Link>
        )}
      </p>
    </footer>
  )
}
