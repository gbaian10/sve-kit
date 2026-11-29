import { useTranslation } from "react-i18next"

import { SITE_BUILD } from "../../app/site-build"
import { useActiveSnapshot } from "../../app/snapshot"
import { Button } from "../../components/ui/Button"
import { SettingRow } from "../../components/ui/SettingRow"
import { useToast } from "../../components/ui/toast-context"
import { RULES_VERSIONS, rulesRegionFor, type SnapshotStatus } from "../../data"
import { parseDataVersion } from "../../domain/parseDataVersion"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"

const ROW = "min-h-14 border-b border-border py-2"
const SEPARATOR = <span className="text-text-3"> · </span>
const SNAPSHOT_DATE = new Intl.DateTimeFormat("sv-SE", {
  dateStyle: "short",
  timeZone: "UTC",
})

type ReadySnapshot = Extract<SnapshotStatus, { state: "ready" }>

/** The lines pasted into bug reports: fixed English keys, whatever the interface language. */
function versionReport(status: SnapshotStatus): string {
  const ready = status.state === "ready" ? status : undefined
  const value = (field: string | undefined) => field ?? `(${status.state})`
  return [
    `site: ${SITE_BUILD.deploy === "prod" ? SITE_BUILD.version : "dev"}`,
    `commit: ${SITE_BUILD.commit}`,
    `deploy: ${SITE_BUILD.deploy}`,
    `data_version: ${value(ready?.dataVersion)}`,
    `format_version: ${value(ready?.formatVersion)}`,
    `manifest: ${value(ready?.manifestHash)}`,
    `rules: jp ${RULES_VERSIONS.jp} / en ${RULES_VERSIONS.en}`,
  ].join("\n")
}

function SnapshotValue({ status }: { readonly status: ReadySnapshot }) {
  const { t } = useTranslation()
  const { publishedAt, formatVersion } = status
  if (formatVersion === undefined)
    return <span className="text-text-3">{t("settings.about.notLoaded")}</span>
  const timestamp = Date.parse(publishedAt ?? "")
  const date = Number.isFinite(timestamp) ? SNAPSHOT_DATE.format(timestamp) : undefined
  return (
    <span className="text-right tabular-nums">
      {date && (
        <>
          <span className="whitespace-nowrap">
            {parseDataVersion(status.dataVersion)?.preview
              ? t("settings.about.previewDate", { date })
              : date}
          </span>
          {SEPARATOR}
        </>
      )}
      <span className="whitespace-nowrap">
        {t("settings.about.schema", { version: formatVersion })}
      </span>
    </span>
  )
}

export function AboutSettings() {
  const { t } = useTranslation()
  const toast = useToast()
  const prefs = usePrefs()
  const { status } = useActiveSnapshot()
  const shownRules = rulesRegionFor(currentUiLanguage(prefs.uiLanguage))
  const ready = status.state === "ready" ? status : undefined
  const snapshotHint =
    ready &&
    (ready.updating ||
      ready.updateError ||
      ready.unconfirmed ||
      ready.entrySource === "previous") ? (
      <>
        {ready.entrySource === "previous" && (
          <div className="text-warning">{t("settings.about.newerData")}</div>
        )}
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
    <section aria-labelledby="settings-about" className="mt-4 rounded-block bg-surface-1 px-4 pb-4">
      <h2 id="settings-about" className="pt-3 text-13 font-semibold text-text-3">
        {t("settings.about.title")}
      </h2>
      <SettingRow className={ROW} label={t("settings.about.site")}>
        <span className="tabular-nums" title={SITE_BUILD.commit}>
          {SITE_BUILD.deploy === "prod" ? SITE_BUILD.version : t("settings.about.siteDev")}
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
      <p className="mt-3 text-13 text-pretty text-text-3">{t("settings.about.copyHint")}</p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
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
