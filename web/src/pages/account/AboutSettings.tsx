import { useEffect, useRef } from "react"
import { useTranslation } from "react-i18next"
import { useLocation } from "react-router"

import { SITE_BUILD } from "../../app/site-build"
import { useActiveSnapshot } from "../../app/snapshot"
import { Button } from "../../components/ui/Button"
import { SettingRow } from "../../components/ui/SettingRow"
import { useToast } from "../../components/ui/toast-context"
import { RULES_VERSIONS, rulesRegionFor, type SnapshotStatus } from "../../data"
import { formatDataVersion } from "../../domain/dataVersion"
import { parseDataVersion } from "../../domain/parseDataVersion"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"

const ROW = "min-h-14 border-b border-border py-2"
const SEPARATOR = <span className="text-text-3"> · </span>

type ReadySnapshot = Extract<SnapshotStatus, { state: "ready" }>

/** The lines pasted into bug reports: fixed English keys, whatever the interface language. */
function versionReport(status: SnapshotStatus): string {
  const ready = status.state === "ready" ? status : undefined
  // Spell out why a field is missing, so a pasted report reads correctly on its own.
  const missing =
    status.state === "error"
      ? "(card data failed to load)"
      : status.state === "ready"
        ? "(not in this snapshot)"
        : "(card data not loaded)"
  const value = (field: string | undefined) => field ?? missing
  return [
    `site: ${SITE_BUILD.deploy === "prod" ? SITE_BUILD.version : SITE_BUILD.deploy}`,
    `commit: ${SITE_BUILD.commit}`,
    `data_version: ${value(ready?.dataVersion)}`,
    `manifest: ${value(ready?.manifestHash)}`,
    `format_version: ${value(ready?.formatVersion)}`,
    `rules: jp ${RULES_VERSIONS.jp} / en ${RULES_VERSIONS.en}`,
  ].join("\n")
}

// The date comes from data_version, like the footer's, so both always show the same day.
function SnapshotValue({ status }: { readonly status: ReadySnapshot }) {
  const { t } = useTranslation()
  const { formatVersion } = status
  if (formatVersion === undefined)
    return <span className="text-text-3">{t("settings.about.notLoaded")}</span>
  return (
    <span className="flex flex-col items-end text-right tabular-nums">
      <span className="flex items-center gap-1.5 whitespace-nowrap">
        {parseDataVersion(status.dataVersion)?.preview && (
          <span className="rounded-pill border border-border px-1.5 text-12 text-text-2">
            {t("settings.about.preview")}
          </span>
        )}
        {formatDataVersion(status.dataVersion)}
      </span>
      <span className="text-13 whitespace-nowrap text-text-3">
        {t("settings.about.format", { version: formatVersion })}
      </span>
    </span>
  )
}

export function AboutSettings() {
  const { t } = useTranslation()
  const toast = useToast()
  const prefs = usePrefs()
  const { status } = useActiveSnapshot()
  const { hash } = useLocation()
  const sectionRef = useRef<HTMLElement>(null)
  // The footer links here; the router does not scroll to a hash on its own.
  useEffect(() => {
    if (hash === "#settings-about") sectionRef.current?.scrollIntoView({ block: "start" })
  }, [hash])
  const shownRules = rulesRegionFor(currentUiLanguage(prefs.uiLanguage))
  const ready = status.state === "ready" ? status : undefined
  // Copying mid-load would paste "(loading)" into a report; a failed or idle state is still worth
  // copying, since that is exactly what the report is about.
  const loading = status.state === "loading"
  const hasNewerData = ready?.entrySource === "previous" && !ready.unconfirmed
  const snapshotHint =
    ready && (ready.updating || ready.updateError || ready.unconfirmed || hasNewerData) ? (
      <>
        {hasNewerData && <div className="text-warning">{t("settings.about.newerData")}</div>}
        {ready.updating && <div>{t("settings.about.updating")}</div>}
        {ready.updateError && (
          <div className="text-warning">{t("settings.about.updateFailed")}</div>
        )}
        {ready.unconfirmed && <div>{t("settings.about.unconfirmed")}</div>}
      </>
    ) : undefined

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(versionReport(status))
      toast.show({ message: t("settings.about.copied") })
    } catch {
      toast.show({ message: t("settings.about.copyFailed") })
    }
  }

  return (
    <section
      ref={sectionRef}
      aria-labelledby="settings-about"
      className="mt-4 scroll-mt-20 rounded-block bg-surface-1 px-4 pb-4"
    >
      <h2 id="settings-about" className="pt-3 text-13 font-semibold text-text-3">
        {t("settings.about.title")}
      </h2>
      <SettingRow className={ROW} label={t("settings.about.site")}>
        <span className="tabular-nums" title={SITE_BUILD.commit}>
          {SITE_BUILD.deploy === "prod"
            ? SITE_BUILD.version
            : SITE_BUILD.deploy === "dev"
              ? t("settings.about.siteDev")
              : t("settings.about.siteLocal")}
          {SEPARATOR}
          <code className="font-mono text-14">{SITE_BUILD.commit.slice(0, 7)}</code>
        </span>
      </SettingRow>
      <SettingRow className={ROW} label={t("settings.about.cards")} hint={snapshotHint}>
        {ready ? (
          <SnapshotValue status={ready} />
        ) : status.state === "loading" ? (
          <span className="text-text-3">{t("settings.about.loading")}</span>
        ) : status.state === "error" ? (
          <span className="text-danger">{t("settings.about.failed")}</span>
        ) : (
          <span className="text-text-3">{t("settings.about.notLoaded")}</span>
        )}
      </SettingRow>
      <SettingRow
        className={ROW}
        stack
        label={t("settings.about.rules")}
        hint={t("settings.about.rulesShown", {
          edition:
            shownRules === "en" ? t("settings.about.editionEn") : t("settings.about.editionJp"),
        })}
      >
        <span className="text-right tabular-nums">
          <span className="whitespace-nowrap">
            {t("settings.about.rulesJp", { version: RULES_VERSIONS.jp })}
          </span>
          {SEPARATOR}
          <span className="whitespace-nowrap">
            {t("settings.about.rulesEn", { version: RULES_VERSIONS.en })}
          </span>
        </span>
      </SettingRow>
      <p className="mt-3 text-13 text-pretty text-text-3">
        {loading ? t("settings.about.copyWaiting") : t("settings.about.copyHint")}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
          disabled={loading}
          onClick={() => {
            void copy()
          }}
        >
          {t("settings.about.copy")}
        </Button>
      </div>
    </section>
  )
}
