// @vitest-environment node
// The production Worker entry (`worker.ts` → `BattleHost` → the engine WebAssembly) with a test
// asset configuration: the synthetic published match stands in for the build's inputs and
// program attachment, which an export-less build does not have. Everything else is the Worker's
// own: loading, routing, the opponent's strategy and its consults.
import { readFileSync } from "node:fs"
import path from "node:path"

import { afterEach, beforeAll, describe, expect, it, vi } from "vitest"

import { initSync, PreparedMatch, SeatStrategy } from "./generated/engine"
import type { Delivery, InitMessage, MatchOptions, SeatMessage } from "./protocol"

const FIXTURES = path.join(import.meta.dirname, "../../../../sim/battle-host/tests/fixtures")
const [document, attachment] = JSON.parse(
  readFileSync(path.join(FIXTURES, "published-battle.json"), "utf8"),
) as [unknown, string]
const INPUTS = JSON.stringify(document)

vi.mock("./assets", () => ({
  BATTLE_CDN: "/cdn",
  battleBuild: { programs: { key: "programs", path: "programs.json", sha256: "", bytes: 0 } },
}))
vi.mock("../../data", async () => {
  const { readFileSync: read } = await import("node:fs")
  const fixtures = (await import("node:path")).join(
    import.meta.dirname,
    "../../../../sim/battle-host/tests/fixtures",
  )
  const [inputs, programs] = JSON.parse(read(`${fixtures}/published-battle.json`, "utf8")) as [
    unknown,
    string,
  ]
  return { loadBattleAssets: () => Promise.resolve([JSON.stringify(inputs), programs]) }
})
vi.mock("./generated/engine", async (original) => {
  const engine = await original<typeof import("./generated/engine")>()
  const { readFileSync: read } = await import("node:fs")
  const wasm = read(new URL("./generated/engine_bg.wasm", import.meta.url))
  return {
    ...engine,
    default: () => {
      engine.initSync({ module: wasm })
      return Promise.resolve()
    },
  }
})

beforeAll(() => {
  initSync({ module: readFileSync(path.join(import.meta.dirname, "generated/engine_bg.wasm")) })
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.resetModules()
  vi.restoreAllMocks()
})

const deck = {
  construction: { kind: "class" as const, value: "ニュートラル" },
  main: Array.from({ length: 8 }, () => "test-t-anchor"),
  evolve: [],
}

/** The opponent at P2 chooses who goes first, so it is consulted before the player answers. */
const OPTIONS: MatchOptions = {
  decks: [deck, deck],
  control: ["player", "player"],
  max_submissions: 10,
  seed: "worker-entry",
  first_chooser: "p2",
  opponent: { seat: "p2", strategy: { kind: "lookahead", budget: { edges: 1_000 } }, seed: "3" },
}

/** Everything that leaves the Worker other than its seat ports. */
interface Outside {
  posted: unknown[]
  logged: unknown[][]
}

/** Run the Worker entry once with `options`; returns the player's port and what left otherwise. */
async function enter(options: MatchOptions) {
  const scope = new EventTarget()
  const outside: Outside = { posted: [], logged: [] }
  vi.stubGlobal(
    "self",
    Object.assign(scope, {
      postMessage: (message: unknown) => {
        outside.posted.push(message)
      },
    }),
  )
  for (const method of ["log", "info", "warn", "error", "debug", "trace"] as const) {
    vi.spyOn(console, method).mockImplementation((...args: unknown[]) => {
      outside.logged.push(args)
    })
  }
  await import("./worker")
  const { port1, port2 } = new MessageChannel()
  const received: SeatMessage[] = []
  const waiters: (() => void)[] = []
  port1.onmessage = (event: MessageEvent<SeatMessage>) => {
    received.push(event.data)
    for (const wake of waiters.splice(0)) wake()
  }
  const until = async (done: (messages: readonly SeatMessage[]) => boolean) => {
    while (!done(received)) {
      await new Promise<void>((resolve) => {
        waiters.push(resolve)
      })
    }
  }
  const init: InitMessage = { kind: "init", options, ports: { p1: port2 } }
  scope.dispatchEvent(new MessageEvent("message", { data: init }))
  return { port: port1, received, until, outside }
}

/**
 * The same match driven directly: the opponent consulted with the same strategy and seed until
 * it is not asked, then the player's concession. Returns every delivery, by seat, and what the
 * strategy sent.
 */
function reference(options: MatchOptions) {
  const prepared = new PreparedMatch(INPUTS, attachment)
  const session = prepared.open(
    JSON.stringify({
      decks: options.decks,
      first_chooser: options.first_chooser,
      seed: options.seed,
      control: options.control,
      max_submissions: options.max_submissions,
    }),
  )
  const opponent = SeatStrategy.create(
    "p2",
    "lookahead",
    prepared.assume(JSON.stringify(options.decks)),
    3n,
    JSON.stringify({ edges: 1_000 }),
  )
  prepared.free()
  const deliveries: Delivery[] = JSON.parse(session.start()) as Delivery[]
  const sent: unknown[] = []
  const asked = () =>
    deliveries.findLast(({ seat, message }) => seat === "p2" && message.kind === "update")?.message
  let consults = 0
  for (;;) {
    const latest = asked()
    if (latest?.kind !== "update" || latest.input.kind !== "question") break
    consults += 1
    const told = JSON.parse(session.consult("p2", `local-ai-${String(consults)}`, opponent)) as {
      sent: unknown
      deliveries: Delivery[]
    }
    sent.push(told.sent)
    deliveries.push(...told.deliveries)
  }
  const concession = { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } }
  deliveries.push(...(JSON.parse(session.submit("p1", JSON.stringify(concession))) as Delivery[]))
  opponent.free()
  session.free()
  return { deliveries, sent, consults }
}

/** Every string inside `value`, keys included. */
function strings(value: unknown, into = new Set<string>()): Set<string> {
  if (typeof value === "string") into.add(value)
  else if (Array.isArray(value)) for (const item of value) strings(item, into)
  else if (value !== null && typeof value === "object") {
    for (const [key, item] of Object.entries(value)) {
      into.add(key)
      strings(item, into)
    }
  }
  return into
}

describe("battle Worker entry", () => {
  it("lets the opponent answer in the Worker and sends the player nothing of its own", async () => {
    const expected = reference(OPTIONS)
    expect(expected.consults).toBeGreaterThan(0)
    const { port, received, until, outside } = await enter(OPTIONS)
    try {
      const ended = (think: number) => (messages: readonly SeatMessage[]) =>
        messages.some((m) => m.kind === "opponent" && m.state === "idle" && m.think === think)
      await until(ended(expected.consults))
      port.postMessage({
        kind: "submit",
        submit: { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } },
      })
      await until((messages) =>
        messages.some((m) => m.kind === "update" && m.input.kind === "finished"),
      )
    } finally {
      port.close()
    }

    // The player was told it all began, saw the opponent answer, and got the official result.
    const kinds = received.map((message) => message.kind)
    expect(kinds[0]).toBe("ready")
    expect(kinds).toContain("receipt")
    const updates = received.filter((message) => message.kind === "update")
    expect(updates.length).toBeGreaterThan(1)
    expect(new Set(updates.map((update) => update.observation.turn.first_player))).toContain("p2")

    // Exactly the player's own deliveries, in order, with the opponent's think around them.
    const own = expected.deliveries
      .filter(({ seat }) => seat === "p1")
      .map(({ message }) => message)
    expect(received.filter((message) => message.kind !== "opponent")).toEqual(own)
    const thinks = received.filter((message) => message.kind === "opponent")
    expect(thinks).toEqual(
      Array.from({ length: expected.consults }, (_, index) => [
        { kind: "opponent", state: "thinking", think: index + 1 },
        { kind: "opponent", state: "idle", think: index + 1 },
      ]).flat(),
    )

    // What only the opponent was told or sent: identifiers such as its private objects, its
    // question and option ids and its request ids (the schema's own words are not private). None
    // of it leaves through any outlet, whole or inside another string.
    const shown = strings(own)
    const opponentOnly = [
      ...strings([expected.deliveries.filter(({ seat }) => seat === "p2"), expected.sent]),
    ].filter((value) => /\d/.test(value) && !shown.has(value))
    expect(opponentOnly.some((value) => value.startsWith("vobj:"))).toBe(true)
    expect(opponentOnly.some((value) => value.startsWith("p2-q"))).toBe(true)
    const outlets = strings([received, outside.posted, outside.logged])
    const text = JSON.stringify([received, outside.posted, outside.logged])
    expect(opponentOnly.filter((value) => outlets.has(value) || text.includes(value))).toEqual([])
    // Nothing of the think itself, and no other outlet at all.
    for (const word of ["sent", "thought", "meter", "candidates", "scores"]) {
      expect(outlets.has(word)).toBe(false)
    }
    expect(text).not.toContain("local-ai")
    expect(outside).toEqual({ posted: [], logged: [] })
  })

  it("refuses an opponent it cannot seat with a fixed code and nothing else", async () => {
    const secret = "secret-limit-7731"
    // A budget field no strategy has, as a corrupted setup might carry it.
    const { port, received, until, outside } = await enter({
      ...OPTIONS,
      opponent: { seat: "p2", strategy: { kind: "lookahead", budget: { [secret]: 1 } } },
    } as MatchOptions)
    try {
      await until((messages) => messages.length > 0)
    } finally {
      port.close()
    }
    expect(received).toEqual([{ kind: "load_error", code: "format" }])
    expect(JSON.stringify([received, outside])).not.toContain(secret)
    expect(outside).toEqual({ posted: [], logged: [] })
  })
})
