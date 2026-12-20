import { readFileSync } from "node:fs"
import { parseArgs } from "node:util"
import { afterAll, describe, expect, it, spyOn } from "bun:test"
import { DiscordAPIError, DiscordjsError, DiscordjsErrorCodes } from "discord.js"

import { ConfigError } from "./config"
import { log, report, reportStart, stopwatch } from "./log"

// What a refused edit looks like: Discord's answer names the fields it refused, and discord.js
// keeps the address (with the interaction's token) and the body it sent. All of it is made up.
const PAYLOAD = "[卡店 A](https://shop.invalid/item/1) · **￥1,980**"
const ADDRESS =
  "https://discord.invalid/api/webhooks/1/made-up-interaction-token/messages/@original"
const refused = () =>
  new DiscordAPIError(
    {
      code: 50035,
      message: "Invalid Form Body",
      errors: { components: { 0: { _errors: [{ code: "BASE_TYPE", message: PAYLOAD }] } } },
    },
    50035,
    400,
    "PATCH",
    ADDRESS,
    { files: undefined, body: { components: [{ type: 10, content: PAYLOAD }] } },
  )

const quiet = spyOn(console, "log").mockImplementation(() => undefined)
afterAll(() => {
  quiet.mockRestore()
})

function recorded(error: unknown): Record<string, unknown> {
  report("interaction-failed", error)
  return JSON.parse(String(quiet.mock.lastCall?.[0])) as Record<string, unknown>
}

describe("what the log says of an error", () => {
  it("is Discord's code and HTTP status for a refused request, and nothing it was sent", () => {
    const error = refused()
    // The message does quote the payload: that is why it is left out.
    expect(error.message).toContain("卡店 A")
    const fields = recorded(error)
    expect(fields).toMatchObject({ error: "DiscordAPIError", code: 50035, status: 400 })
    for (const secret of [
      "卡店",
      "1,980",
      "shop.invalid",
      "discord.invalid",
      "made-up-interaction",
    ])
      expect(JSON.stringify(fields)).not.toContain(secret)
  })

  it("reports the class and cause without the raw stack or system errors", () => {
    const offline = Object.assign(new TypeError("fetch failed for https://shop.invalid/x"), {
      cause: Object.assign(new Error("connect to shop.invalid"), { code: "ECONNREFUSED" }),
    })
    const fields = recorded(offline)
    expect(fields).toMatchObject({ error: "TypeError", cause: "Error" })
    for (const key of ["at", "cause_code", "code"]) expect(fields).not.toHaveProperty(key)
    expect(JSON.stringify(fields)).not.toContain("shop.invalid")
  })

  it("never repeats a value that only looks like a name or a code", () => {
    const odd = Object.assign(new Error("x"), { code: "卡店 A ￥1,980", status: "400 卡店 A" })
    odd.name = "PrivateLabel"
    odd.stack = "Error\n    at handler (/private/PrivateLabel:1:1)"
    expect(recorded(odd)).toMatchObject({ error: "Error" })
    expect(JSON.stringify(recorded(odd))).not.toMatch(/PrivateLabel|卡店|1,980/u)
    // Something thrown that is no error: only what kind of thing it was.
    expect(recorded("卡店 A ￥1,980")).toMatchObject({ error: "string" })
    expect(recorded(undefined)).toMatchObject({ error: "undefined" })
  })

  it("names the innermost stage a stopwatch was timing when it was thrown", async () => {
    const watch = stopwatch()
    const error = refused()
    await expect(
      watch.time("draw", () => watch.time("price", () => Promise.reject(error))),
    ).rejects.toBe(error)
    expect(recorded(error)["stage"]).toBe("price")
    // Both stages are still timed.
    expect(Object.keys(watch.spans).sort()).toEqual(["draw_ms", "price_ms"])
    expect(recorded(new Error("thrown outside any stage"))["stage"]).toBeUndefined()
  })

  it("writes one line with the event, what it was given and those fields", () => {
    report("price-interaction-failed", refused())
    const [line] = quiet.mock.calls.map(([text]) => String(text))
    expect(JSON.parse(line ?? "{}")).toMatchObject({
      event: "price-interaction-failed",
      error: "DiscordAPIError",
      code: 50035,
      status: 400,
    })
    expect(line).not.toContain("卡店")
    expect(line).not.toContain("invalid")
  })
})

describe("the time of a line", () => {
  it("is written out, for a person reading the log", () => {
    log("ready", { guilds: 1 })
    report("interaction-failed", new Error("x"))
    for (const [text] of quiet.mock.calls) {
      const { time } = JSON.parse(String(text)) as { time: unknown }
      expect(time).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$/u)
    }
    expect(quiet).toHaveBeenCalledTimes(2)
  })
})

describe("what the log says of a start that failed", () => {
  const started = (...args: Parameters<typeof reportStart>): Record<string, unknown> => {
    reportStart(...args)
    return JSON.parse(String(quiet.mock.lastCall?.[0])) as Record<string, unknown>
  }

  it("gives a settings error's own sentence, which names the setting and not its value", () => {
    const error = new ConfigError("DEFAULT_LANG must be zh-Hant, ja or en")
    expect(started("settings-failed", error, "settings", error.message)).toMatchObject({
      event: "settings-failed",
      step: "settings",
      reason: "DEFAULT_LANG must be zh-Hant, ja or en",
    })
  })

  it("names the step and Node's code for a file that is not there, its own or its cause's", () => {
    let missing: unknown
    try {
      readFileSync("/nonexistent/snapshots/index.json")
    } catch (error) {
      missing = error
    }
    expect(started("start-failed", missing, "data")).toMatchObject({
      error: "Error",
      code: "ENOENT",
      step: "data",
    })
    const wrapped = new ConfigError("cannot read the settings file", { cause: missing })
    const fields = started("settings-failed", wrapped, "settings", wrapped.message)
    expect(fields).toMatchObject({ code: "ENOENT", reason: "cannot read the settings file" })
    // The path the error names is in its message, which is never written.
    expect(JSON.stringify(fields)).not.toContain("nonexistent")
  })

  it("names what discord.js refused at login, and Discord's code for a refused request", () => {
    // Built as discord.js builds it: the class has no public constructor.
    const login: unknown = Reflect.construct(DiscordjsError, [DiscordjsErrorCodes.TokenInvalid])
    expect(started("start-failed", login, "connect")).toMatchObject({
      code: "TokenInvalid",
      step: "connect",
    })
    expect(started("start-failed", refused(), "register")).toMatchObject({
      error: "DiscordAPIError",
      code: 50035,
      status: 400,
      step: "register",
    })
  })

  it("reports an invalid startup option without repeating its name", () => {
    let invalid: unknown
    try {
      parseArgs({ args: ["--sample-private-option"] })
    } catch (error) {
      invalid = error
    }
    const fields = started("start-failed", invalid, "settings")
    expect(fields["code"]).toBe("ERR_PARSE_ARGS_UNKNOWN_OPTION")
    expect(JSON.stringify(fields)).not.toContain("sample-private-option")
  })

  it("repeats no code that is not one of Node's or discord.js's fixed words", () => {
    for (const code of [
      "卡店 A ￥1,980",
      "PrivateLabel",
      "E_PRIVATE_LABEL",
      "e_lowercase",
      "E",
      1980,
    ]) {
      const fields = started("start-failed", Object.assign(new Error("x"), { code }), "data")
      expect(fields).not.toHaveProperty("code")
      expect(fields).toMatchObject({ error: "Error", step: "data" })
    }
  })

  it("leaves the code of a system error out of a failed interaction, as before", () => {
    const offline = Object.assign(new TypeError("fetch failed"), {
      cause: Object.assign(new Error("connect"), { code: "ECONNREFUSED" }),
    })
    report("interaction-failed", offline)
    const fields = JSON.parse(String(quiet.mock.lastCall?.[0])) as Record<string, unknown>
    expect(fields).not.toHaveProperty("code")
    expect(started("start-failed", offline, "connect")).toMatchObject({ code: "ECONNREFUSED" })
  })
})
