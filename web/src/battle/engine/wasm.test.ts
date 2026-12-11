// @vitest-environment node
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import path from "node:path"
import { Worker } from "node:worker_threads"

import { beforeAll, describe, expect, it } from "vitest"

import type { Question } from "../contract"
import { initSync, PreparedMatch, SeatStrategy } from "./generated/engine"
import { BattleHost } from "./host"
import type { BattleUpdate, Command, Delivery, MatchOptions, Seat, SeatMessage } from "./protocol"
import { SEATS } from "./protocol"

beforeAll(() => {
  initSync({ module: readFileSync(path.join(import.meta.dirname, "generated/engine_bg.wasm")) })
})

/** A fixture of the native host's tests, so both targets are held to the same file. */
function hostFixture(name: string): unknown {
  const fixtures = path.join(import.meta.dirname, "../../../../sim/battle-host/tests/fixtures")
  return JSON.parse(readFileSync(path.join(fixtures, name), "utf8"))
}

type NamedStrategy =
  | { strategy: "random"; seed: number }
  | { strategy: "basic" }
  | { strategy: "lookahead"; seed: number }

/** One consulted answer as the native test states it from the host's messages. */
interface StrategyStep {
  seat: Seat
  question: string
  use: string
  sent: Command
  result: string | undefined
  events: string
}

interface StrategyMatch {
  setup: MatchOptions
  seats: [NamedStrategy, NamedStrategy]
  steps: StrategyStep[]
  winner: Seat | null
}

interface WorkerMatch {
  start: string
  answers: string[]
}

async function playInWorker(
  recorded: StrategyMatch,
  inputs: string,
  programs: string,
): Promise<WorkerMatch> {
  const worker = new Worker(
    new URL(
      "../../../../sim/battle-host/tests/fixtures/strategy-match.worker.mjs",
      import.meta.url,
    ),
  )
  try {
    return await new Promise<WorkerMatch>((resolve, reject) => {
      worker.once("message", resolve)
      worker.once("error", reject)
      worker.postMessage({
        wasm: readFileSync(path.join(import.meta.dirname, "generated/engine_bg.wasm")),
        inputs,
        programs,
        setup: recorded.setup,
        seats: recorded.seats,
        actors: recorded.steps.map((step) => step.seat),
      })
    })
  } finally {
    await worker.terminate()
  }
}

function asked(
  latest: ReadonlyMap<Seat, BattleUpdate>,
): { seat: Seat; question: Question } | undefined {
  for (const seat of SEATS) {
    const input = latest.get(seat)?.input
    if (input?.kind === "question") return { seat, question: input.question }
  }
  return undefined
}

const sha256 = (text: string) => createHash("sha256").update(text).digest("hex")
const content = (id: string, sha: string) => ({ id, sha256: sha })
const programs = JSON.stringify({
  format_version: "4.2.0",
  entries: [],
  printings: {},
  trigger_icons: {},
})
const manifest = "1".repeat(64)

function inputs(programHash = sha256(programs)): string {
  return JSON.stringify({
    snapshot: "",
    keywords: JSON.stringify({ format: 1, kind: "keyword_registry", rule_names: {} }),
    rules: "{}",
    references: {
      region: "jp",
      snapshot_sha256: sha256(""),
      faces: [],
      wording: { manifest_sha256: `sha256:${manifest}`, faces: [] },
      rules: null,
    },
    printings: [],
    engine_identity: { Resolved: { region: "jp", snapshot_sha256: sha256(""), faces: [] } },
    identity: {
      snapshot: content("snapshot", manifest),
      programs: content("programs", programHash),
      engine: content("engine", "2".repeat(64)),
      rules: content("rules", sha256("{}")),
      region: "jp",
    },
  })
}

function receive(channel: MessageChannel): Promise<SeatMessage[]> {
  return new Promise((resolve) => {
    const messages: SeatMessage[] = []
    channel.port1.onmessage = (event: MessageEvent<SeatMessage>) => {
      if (event.data.kind === "baseline_start" && event.data.request_id === "test-barrier") {
        resolve(messages)
        return
      }
      messages.push(event.data)
      if (messages.length === 1) {
        // A marker sent on the same port arrives after the complete failure delivery.
        channel.port2.postMessage({ kind: "baseline_start", request_id: "test-barrier" })
      }
    }
  })
}

describe("engine WebAssembly", () => {
  it("rejects malformed inputs, an unpinned attachment and unusable programs with codes only", () => {
    expect(() => new PreparedMatch("{}", programs)).toThrow(/^format$/)
    expect(() => new PreparedMatch(inputs(), programs.replace("4.2.0", "4.1.0"))).toThrow(
      /^identity$/,
    )
    expect(() => new PreparedMatch(inputs(sha256("[")), "[")).toThrow(/^selection$/)
    expect(() => new PreparedMatch(inputs(), programs)).toThrow(/^selection$/)
  })

  it("routes two different WebAssembly deck errors to the submitting port", async () => {
    const [document, attachment] = hostFixture("published-battle.json") as [unknown, string]
    const prepared = new PreparedMatch(JSON.stringify(document), attachment)
    const deck = (printing: string): MatchOptions["decks"][number] => ({
      construction: { kind: "class", value: "ニュートラル" },
      main: Array.from({ length: 8 }, () => printing),
      evolve: [],
    })
    try {
      for (const [printing, code] of [
        ["unavailable", "deck_printing"],
        ["test-t-unused", "deck_admission"],
      ] as const) {
        const p1 = new MessageChannel()
        const p2 = new MessageChannel()
        try {
          const received = Promise.all([receive(p1), receive(p2)])
          const host = new BattleHost((setup) => Promise.resolve({ session: prepared.open(setup) }))
          host.init({
            kind: "init",
            options: {
              decks: [deck("test-t-anchor"), deck(printing)],
              control: ["player", "player"],
              first_chooser: "p1",
              seed: "load",
              max_submissions: 10,
            },
            ports: { p1: p1.port2, p2: p2.port2 },
          })
          await expect(received).resolves.toEqual([
            [{ kind: "load_error", code: "match" }],
            [{ kind: "load_error", code }],
          ])
        } finally {
          for (const channel of [p1, p2]) {
            channel.port1.close()
            channel.port2.close()
          }
        }
      }
    } finally {
      prepared.free()
    }
  })

  it("refuses a malformed seat control as a format load error on every port", async () => {
    const [document, attachment] = hostFixture("published-battle.json") as [unknown, string]
    const prepared = new PreparedMatch(JSON.stringify(document), attachment)
    const deck: MatchOptions["decks"][number] = {
      construction: { kind: "class", value: "ニュートラル" },
      main: Array.from({ length: 8 }, () => "test-t-anchor"),
      evolve: [],
    }
    const p1 = new MessageChannel()
    const p2 = new MessageChannel()
    try {
      const received = Promise.all([receive(p1), receive(p2)])
      const host = new BattleHost((setup) => Promise.resolve({ session: prepared.open(setup) }))
      host.init({
        kind: "init",
        options: {
          decks: [deck, deck],
          control: null as unknown as MatchOptions["control"],
          first_chooser: "p1",
          seed: "load",
          max_submissions: 10,
        },
        ports: { p1: p1.port2, p2: p2.port2 },
      })
      await expect(received).resolves.toEqual([
        [{ kind: "load_error", code: "format" }],
        [{ kind: "load_error", code: "format" }],
      ])
    } finally {
      for (const channel of [p1, p2]) {
        channel.port1.close()
        channel.port2.close()
      }
      prepared.free()
    }
  })

  it("seats roster strategies only within their own limits, refusing by code only", () => {
    const [document, attachment] = hostFixture("published-battle.json") as [unknown, string]
    const prepared = new PreparedMatch(JSON.stringify(document), attachment)
    const deck = (main: string[]) => ({
      construction: { kind: "class", value: "ニュートラル" },
      main,
      evolve: [],
    })
    try {
      const lists = JSON.stringify([deck(["test-t-anchor"]), deck(["test-t-anchor"])])
      expect(SeatStrategy.supposes("lookahead")).toBe(true)
      expect(SeatStrategy.supposes("fable-v2.1@456")).toBe(true)
      expect(SeatStrategy.supposes("basic")).toBe(false)
      expect(SeatStrategy.supposes("opus")).toBe(false)
      const seated = [
        SeatStrategy.create("p1", "basic", undefined, 0n, "{}"),
        SeatStrategy.create("p2", "random", undefined, 2n ** 64n - 1n, "{}"),
        SeatStrategy.create("p2", "fable-v2.1@456", prepared.assume(lists), 1n, "{}"),
        SeatStrategy.create("p2", "lookahead", prepared.assume(lists), 1n, '{"edges":1000}'),
        SeatStrategy.create("p1", "lookahead", undefined, 1n, '{"edges":5000,"candidates":64}'),
      ]
      for (const strategy of seated) strategy.free()
      const refused: [string, string, string][] = [
        ["p3", "basic", "{}"],
        ["p1", "opus", "{}"],
        ["p1", "basic", '{"edges":1}'],
        ["p1", "lookahead", '{"edges":5001}'],
        ["p1", "lookahead", '{"candidates":0}'],
        ["p1", "lookahead", '{"style":"secret-77"}'],
        ["p1", "lookahead", "not json"],
      ]
      for (const [seat, kind, budget] of refused) {
        expect(() => SeatStrategy.create(seat, kind, undefined, 1n, budget)).toThrow(/^format$/)
      }
      expect(() => prepared.assume("{}")).toThrow(/^format$/)
      expect(() => prepared.assume(JSON.stringify([deck(["test-t-absent"]), deck([])]))).toThrow(
        /^deck_printing$/,
      )
    } finally {
      prepared.free()
    }
  })

  it("has the Worker strategies give the native host's answers to the same questions", async () => {
    const [document, attachment] = hostFixture("published-battle.json") as [unknown, string]
    for (const recorded of hostFixture("strategy-matches.json") as StrategyMatch[]) {
      const match = await playInWorker(recorded, JSON.stringify(document), attachment)
      const latest = new Map<Seat, BattleUpdate>()
      const absorb = (deliveries: Delivery[]) => {
        for (const { seat, message } of deliveries) {
          if (message.kind === "update") latest.set(seat, message)
        }
      }
      absorb(JSON.parse(match.start) as Delivery[])
      const steps: StrategyStep[] = []
      for (const text of match.answers) {
        const stop = asked(latest)
        if (stop === undefined)
          throw new Error("the Worker returned an answer after the match ended")
        const { seat, question } = stop
        const told = JSON.parse(text) as { sent: Command | null; deliveries: Delivery[] } | null
        if (told === null || told.sent === null)
          throw new Error(`${seat} gave no command for ${question.id}`)
        const receipt = told.deliveries.flatMap(({ message }) =>
          message.kind === "receipt" ? [message.result] : [],
        )
        const events = told.deliveries
          .flatMap(({ seat: to, message }) =>
            to === seat && message.kind === "update" && message.events.status === "available"
              ? message.events.batches
              : [],
          )
          .flatMap((batch) => batch.events.map((event) => event.body.kind))
        steps.push({
          seat,
          question: question.id,
          use: question.use,
          sent: told.sent,
          result: receipt[0],
          events: events.join(" "),
        })
        absorb(told.deliveries)
      }
      const results = SEATS.map((seat) => {
        const input = latest.get(seat)?.input
        return input?.kind === "finished" ? input.winner : undefined
      })
      expect(steps).toEqual(recorded.steps)
      expect(results).toEqual([recorded.winner, recorded.winner])
    }
  })
})
