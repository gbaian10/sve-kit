import { newest, versionOf } from "./bundle"
import type { RulesRegion } from "./model"

// Only the index's version string is imported, so the settings page does not pull in the rules text.
const INDEX_VERSIONS: Record<RulesRegion, Readonly<Record<string, string>>> = {
  jp: import.meta.glob<string>("../../../../authored/rules/comprehensive/jp/*/index.json", {
    import: "version",
    eager: true,
  }),
  en: import.meta.glob<string>("../../../../authored/rules/comprehensive/en/*/index.json", {
    import: "version",
    eager: true,
  }),
}

/** The version the rules page shows for one edition: its index in the newest version folder. */
function rulesVersionOf(indexes: Readonly<Record<string, string>>): string {
  const folder = newest(Object.keys(indexes).map(versionOf))
  const version = Object.entries(indexes).find(([path]) => versionOf(path) === folder)?.[1]
  if (version === undefined) throw new Error("comprehensive rules: no index.json")
  return version
}

export const RULES_VERSIONS: Readonly<Record<RulesRegion, string>> = {
  jp: rulesVersionOf(INDEX_VERSIONS.jp),
  en: rulesVersionOf(INDEX_VERSIONS.en),
}
