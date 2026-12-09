// @vitest-environment node
// The production Worker entry (`worker.ts` → `BattleHost` → the engine WebAssembly) with a test
// asset configuration: the synthetic published match stands in for the build's inputs and
// program attachment, which an export-less build does not have. Everything else is the Worker's
// own: loading, routing, the opponent's strategy and its consults.
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import path from "node:path"

import { afterEach, beforeAll, describe, expect, it, vi } from "vitest"

import { boardOf, SeatBoard } from "../board"
import { initSync, PreparedMatch, SeatStrategy } from "./generated/engine"
import type { Command, Delivery, InitMessage, MatchOptions, Seat, SeatMessage } from "./protocol"

const FIXTURES = path.join(import.meta.dirname, "../../../../sim/battle-host/tests/fixtures")
const [document, attachment] = JSON.parse(
  readFileSync(path.join(FIXTURES, "published-battle.json"), "utf8"),
) as [unknown, string]
const INPUTS = JSON.stringify(document)
const WASM = Uint8Array.from(readFileSync(new URL("./generated/engine_bg.wasm", import.meta.url)))
const CDN = "https://cdn.example.test"
const program = "programs.json"

vi.mock("./generated/battle-build", () => ({
  default: {
    programs: {
      key: "programs",
      path: program,
      sha256: `sha256:${createHash("sha256").update(attachment).digest("hex")}`,
      bytes: Buffer.byteLength(attachment),
    },
  },
}))

beforeAll(() => {
  initSync({ module: WASM })
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.unstubAllEnvs()
  vi.resetModules()
  vi.restoreAllMocks()
})

interface RecordedMatch {
  setup: MatchOptions
  seats: { strategy: string; seed?: number }[]
  steps: { seat: Seat; sent: Command }[]
  winner: Seat | null
}

const matches = JSON.parse(
  readFileSync(path.join(FIXTURES, "strategy-matches.json"), "utf8"),
) as RecordedMatch[]
const recorded = matches.find((match) => match.seats[0]?.strategy === "lookahead")
if (recorded === undefined) throw new Error("missing one-step match")

const OPTIONS: MatchOptions = {
  ...recorded.setup,
  opponent: { seat: "p1", strategy: { kind: "lookahead" }, seed: String(recorded.seats[0]?.seed) },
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
  vi.stubEnv("VITE_CDN_BASE", CDN)
  const assets = new Map([
    [new URL("./generated/battle-inputs.json", import.meta.url).href, () => new Response(INPUTS)],
    [`${CDN}/${program}`, () => new Response(attachment)],
    [
      new URL("./generated/engine_bg.wasm", import.meta.url).href,
      () => new Response(WASM, { headers: { "content-type": "application/wasm" } }),
    ],
  ])
  vi.stubGlobal("fetch", (url: string | URL) => {
    const asset = assets.get(String(url))
    return Promise.resolve(asset?.() ?? new Response(null, { status: 404 }))
  })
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
      if (received.some((m) => m.kind === "host_error" || m.kind === "load_error")) {
        throw new Error("the Worker stopped before the expected message")
      }
      await new Promise<void>((resolve) => {
        waiters.push(resolve)
      })
    }
  }
  const init: InitMessage = { kind: "init", options, ports: { p2: port2 } }
  scope.dispatchEvent(new MessageEvent("message", { data: init }))
  return {
    port: port1,
    received,
    until,
    outside,
    close: () => {
      port1.close()
      port2.close()
    },
  }
}

const playerAnswer = (index: number, command: Command) => ({
  kind: "submit" as const,
  request_id: `p2-c${String(index + 1)}`,
  command,
})

function reference({ setup, seats, steps }: RecordedMatch) {
  const prepared = new PreparedMatch(INPUTS, attachment)
  const session = prepared.open(JSON.stringify(setup))
  const opponent = SeatStrategy.create(
    "p1",
    "lookahead",
    prepared.assume(JSON.stringify(setup.decks)),
    BigInt(seats[0]?.seed ?? 0),
    "{}",
  )
  prepared.free()
  const deliveries: Delivery[] = JSON.parse(session.start()) as Delivery[]
  const sent: unknown[] = []
  let consults = 0
  let submits = 0
  try {
    for (const step of steps) {
      if (step.seat === "p2") {
        const answer = playerAnswer(submits++, step.sent)
        deliveries.push(...(JSON.parse(session.submit("p2", JSON.stringify(answer))) as Delivery[]))
      } else {
        const told = JSON.parse(
          session.consult("p1", `recorded-${String(++consults)}`, opponent),
        ) as {
          sent: Command
          deliveries: Delivery[]
        }
        expect(told.sent).toEqual(step.sent)
        sent.push(told.sent)
        deliveries.push(...told.deliveries)
      }
    }
    // Each seat's boards as its channel rebuilds them.
    const boards = { p1: new SeatBoard(), p2: new SeatBoard() }
    const whole = deliveries.map(({ seat, message }) => ({
      seat,
      message: message.kind === "update" ? boards[seat].resolve(message) : message,
    }))
    expect(
      deliveries.some(({ message }) => message.kind === "update" && message.board.kind === "delta"),
    ).toBe(true)
    // The changes rebuilt exactly the board the engine sends whole when asked for it again.
    for (const seat of ["p1", "p2"] as const) {
      const rebuilt = whole.findLast(
        (delivery) => delivery.seat === seat && delivery.message.kind === "update",
      )
      const fresh = (JSON.parse(session.baseline(seat)) as Delivery[]).find(
        (delivery) => delivery.message.kind === "update",
      )
      if (rebuilt?.message.kind !== "update" || fresh?.message.kind !== "update")
        throw new Error(`no board for ${seat}`)
      expect(fresh.message.board.kind).toBe("baseline")
      expect(boardOf(rebuilt.message)).toEqual(boardOf(fresh.message))
    }
    return { deliveries, whole, sent, consults }
  } finally {
    opponent.free()
    session.free()
  }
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
    const expected = reference(recorded)
    expect(expected.consults).toBeGreaterThan(0)
    const { port, received, until, outside, close } = await enter(OPTIONS)
    try {
      const playerSteps = recorded.steps.filter(({ seat }) => seat === "p2")
      for (const [index, { sent }] of playerSteps.entries()) {
        if (sent.kind === "concede") throw new Error("the recorded match must play to completion")
        await until((messages) =>
          messages.some(
            (m) =>
              m.kind === "update" &&
              m.input.kind === "question" &&
              m.input.question.id === sent.question_id,
          ),
        )
        port.postMessage({ kind: "submit", submit: playerAnswer(index, sent) })
      }
      await until((messages) =>
        messages.some((m) => m.kind === "update" && m.input.kind === "finished"),
      )
    } finally {
      close()
    }

    // The player was told it all began, saw the opponent answer, and got the official result.
    const kinds = received.map((message) => message.kind)
    expect(kinds[0]).toBe("ready")
    expect(kinds).toContain("receipt")
    const board = new SeatBoard()
    const updates = received
      .filter((message) => message.kind === "update")
      .map((update) => board.resolve(update))
    expect(updates.length).toBeGreaterThan(1)
    expect(updates.at(-1)?.input).toMatchObject({ kind: "finished", winner: recorded.winner })

    // Exactly the player's own deliveries as the engine sent them, board changes included, in
    // order, with the opponent's think around them.
    const own = expected.deliveries
      .filter(({ seat }) => seat === "p2")
      .map(({ message }) => message)
    expect(received.filter((message) => message.kind !== "opponent")).toEqual(own)
    const thinks = received.filter((message) => message.kind === "opponent")
    expect(thinks).toEqual(
      Array.from({ length: expected.consults }, (_, index) => [
        { kind: "opponent", state: "thinking", think: index + 1 },
        { kind: "opponent", state: "idle", think: index + 1 },
      ]).flat(),
    )

    const firstHand = expected.whole.find(
      ({ seat, message }) =>
        seat === "p1" &&
        message.kind === "update" &&
        message.input.kind === "question" &&
        message.input.question.use === "mulligan",
    )?.message
    if (firstHand?.kind !== "update") throw new Error("the opponent never saw its opening hand")
    const privateHandles = boardOf(firstHand).players[0].zones.hand.cards.map(
      ({ object }) => object,
    )
    expect(privateHandles.length).toBeGreaterThan(0)
    const seenHand = updates.find((update) => boardOf(update).players[0].zones.hand.count > 0)
    if (seenHand === undefined) throw new Error("the player never saw the opponent's hand")
    expect(boardOf(seenHand).players[0].zones.hand.cards).toEqual([])

    // What only the opponent was told or sent: identifiers such as its private objects, its
    // question and option ids and its request ids (the schema's own words are not private). None
    // of it leaves through any outlet, whole or inside another string.
    const shown = strings(own)
    const opponentOnly = [
      ...strings([expected.whole.filter(({ seat }) => seat === "p1"), expected.sent]),
    ].filter((value) => /\d/.test(value) && !shown.has(value))
    expect(opponentOnly.some((value) => value.startsWith("vobj:"))).toBe(true)
    expect(opponentOnly.some((value) => value.startsWith("p1-q"))).toBe(true)
    const outlets = strings([received, outside.posted, outside.logged])
    const text = JSON.stringify([received, outside.posted, outside.logged])
    expect(privateHandles.filter((handle) => text.includes(handle))).toEqual([])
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
    const { received, until, outside, close } = await enter({
      ...OPTIONS,
      opponent: { seat: "p1", strategy: { kind: "lookahead", budget: { [secret]: 1 } } },
    } as MatchOptions)
    try {
      await until((messages) => messages.length > 0)
    } finally {
      close()
    }
    expect(received).toEqual([{ kind: "load_error", code: "format" }])
    expect(JSON.stringify([received, outside])).not.toContain(secret)
    expect(outside).toEqual({ posted: [], logged: [] })
  })
})
