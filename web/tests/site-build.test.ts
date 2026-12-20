import { execFileSync } from "node:child_process"

import { describe, expect, it } from "vitest"

import { siteBuild } from "../vite.config"

const SHA = "0123456789abcdef0123456789abcdef01234567"

describe("site build identity", () => {
  it("defaults to a dev build of the checked-out commit", () => {
    const commit = execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim()
    expect(siteBuild({})).toEqual({ deploy: "local", version: "", commit })
    expect(siteBuild({ SVE_SITE_DEPLOY: "", SVE_SITE_COMMIT: "" })).toEqual(siteBuild({}))
    expect(siteBuild({ SVE_SITE_DEPLOY: "dev" })).toEqual({ deploy: "dev", version: "", commit })
  })

  it("takes a prod release's calendar version and an explicit commit", () => {
    expect(
      siteBuild({ SVE_SITE_DEPLOY: "prod", SVE_SITE_VERSION: "26.11.29", SVE_SITE_COMMIT: SHA }),
    ).toEqual({ deploy: "prod", version: "26.11.29", commit: SHA })
  })

  it.each(["26.01.5", "26.13.1", "26.1.32", "26.2.29", "26.4.31", "2026.1.5", ""])(
    "rejects prod version %j",
    (version) => {
      expect(() => siteBuild({ SVE_SITE_DEPLOY: "prod", SVE_SITE_VERSION: version })).toThrow(
        "YY.M.D",
      )
    },
  )

  it("keeps calendar versions off the dev site", () => {
    expect(() => siteBuild({ SVE_SITE_VERSION: "26.11.29" })).toThrow("only for prod")
  })

  it("rejects other deploy targets and short commits", () => {
    expect(() => siteBuild({ SVE_SITE_DEPLOY: "staging" })).toThrow("local, dev or prod")
    expect(() => siteBuild({ SVE_SITE_COMMIT: "f8b70b0" })).toThrow("full SHA-1")
  })
})
