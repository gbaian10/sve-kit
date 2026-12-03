declare const SVE_PRICES_ENABLED: boolean

interface ImportMetaEnv {
  /** Snapshot root the built app reads; dev defaults to the Vite `/cdn` middleware. */
  readonly VITE_CDN_BASE?: string
  /** "1" in dev builds only: adds the battle screen at `/play` (src/app/routes.tsx). */
  readonly VITE_DEV_ONLY_PLAY?: string
  readonly VITE_TURNSTILE_SITE_KEY?: string
  /** Injected by vite.config: "1" when SVE_PREVIEW_DIR was set for this dev server. */
  readonly SVE_PREVIEW_CONFIGURED?: string
  /** Injected by vite.config: "1" when `/cdn` serves the committed fixture (no SVE_EXPORT_DIR). */
  readonly SVE_CDN_IS_FIXTURE?: string
  /** Injected by vite.config: JSON of the ONNX Runtime version and the pinned binaries' hashes. */
  readonly SVE_SCAN_RUNTIME_PINS: string
  /** Injected by vite.config: "local", "dev" or "prod" (SVE_SITE_DEPLOY, default local). */
  readonly SVE_SITE_DEPLOY: "local" | "dev" | "prod"
  /** Injected by vite.config: the release's `YY.M.D` on prod builds, empty on dev. */
  readonly SVE_SITE_VERSION: string
  /** Injected by vite.config: the full commit the site was built from. */
  readonly SVE_SITE_COMMIT: string
  readonly SVE_SENTRY_SAMPLE_RATE: number
}
