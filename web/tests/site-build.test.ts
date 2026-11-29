import { describe, expect, it } from "vitest"

import { siteBuild } from "../vite.config"

const SHA = "0123456789abcdef0123456789abcdef01234567"
const head = () => `${SHA}\n`

describe("site build identity", () => {
  it("defaults to a dev build of the checked-out commit", () => {
    expect(siteBuild({}, head)).toEqual({ deploy: "dev", version: "", commit: SHA })
  })

  it("takes a prod release's calendar version and an explicit commit", () => {
    const commit = "f".repeat(40)
    expect(
      siteBuild(
        { SVE_SITE_DEPLOY: "prod", SVE_SITE_VERSION: "26.11.29", SVE_SITE_COMMIT: commit },
        () => {
          throw new Error("git must not run when the commit is given")
        },
      ),
    ).toEqual({ deploy: "prod", version: "26.11.29", commit })
  })

  it.each(["26.01.5", "26.13.1", "26.1.32", "2026.1.5", ""])(
    "rejects prod version %j",
    (version) => {
      expect(() => siteBuild({ SVE_SITE_DEPLOY: "prod", SVE_SITE_VERSION: version }, head)).toThrow(
        "YY.M.D",
      )
    },
  )

  it("keeps calendar versions off the dev site", () => {
    expect(() => siteBuild({ SVE_SITE_VERSION: "26.11.29" }, head)).toThrow("only for prod")
  })

  it("rejects other deploy targets and short commits", () => {
    expect(() => siteBuild({ SVE_SITE_DEPLOY: "staging" }, head)).toThrow("dev or prod")
    expect(() => siteBuild({ SVE_SITE_COMMIT: "f8b70b0" }, head)).toThrow("full SHA-1")
  })
})
