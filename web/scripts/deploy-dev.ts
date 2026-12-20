import { execFileSync } from "node:child_process"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { nonEmpty } from "../src/domain/non-empty"

const release =
  nonEmpty(process.env["SVE_SITE_COMMIT"]?.trim()) ??
  execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim()

execFileSync("bun", ["run", "build:all"], {
  stdio: "inherit",
  env: {
    ...process.env,
    SVE_SITE_COMMIT: release,
    SVE_SITE_DEPLOY: "dev",
    VITE_CDN_BASE: "/cdn-preview",
    VITE_DEV_ONLY_PLAY: "1",
    VITE_TURNSTILE_SITE_KEY: "1x00000000000000000000AA",
  },
})

const { SENTRY_AUTH_TOKEN: token, ...wranglerEnv } = process.env
const wrangler = (...args: string[]) =>
  execFileSync("wrangler", ["deploy", "--config", "wrangler.dev.jsonc", ...args], {
    stdio: "inherit",
    env: wranglerEnv,
  })
const bindings = ["--var", `SVE_SITE_COMMIT:${release}`]

if (!token) {
  process.stdout.write("Sentry: skipping Worker source map upload (SENTRY_AUTH_TOKEN is unset).\n")
  wrangler(...bindings)
} else {
  const output = mkdtempSync(join(tmpdir(), "sve-worker-"))
  try {
    wrangler("--dry-run", "--outdir", output, "--upload-source-maps")
    const sentry = (...args: string[]) =>
      execFileSync("sentry", args, {
        stdio: "inherit",
        env: {
          ...process.env,
          SENTRY_ORG: "svekit",
          SENTRY_PROJECT: "svekit-worker",
          SENTRY_FORCE_ENV_TOKEN: "1",
        },
      })
    sentry("sourcemap", "inject", output)
    sentry("sourcemap", "upload", "--release", release, output)
    const bundle = join(output, "worker.js")
    // Keep the uploaded Debug ID and the mapped code positions on the deployed bundle.
    writeFileSync(bundle, readFileSync(bundle, "utf8").replace(/^\/\/# sourceMappingURL=.*$/m, ""))
    wrangler(bundle, "--no-bundle", ...bindings)
  } finally {
    rmSync(output, { recursive: true, force: true })
  }
}
