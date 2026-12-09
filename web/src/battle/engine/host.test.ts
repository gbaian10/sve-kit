// @vitest-environment node
import { readFileSync } from "node:fs"
import path from "node:path"

import { describe, expect, it } from "vitest"

import { boardOf } from "../board"
import { type Notice, type Submit, validateHostMessage } from "../contract"
import { BattleHost, type EngineSession, type EngineStrategy, type SeatPort } from "./host"
import type {
  BattleUpdate,
  Delivery,
  InitMessage,
  MatchOptions,
  Seat,
  SeatMessage,
  SeatRequest,
} from "./protocol"

class FakePort implements SeatPort {
  readonly received: SeatMessage[] = []
  onmessage: ((event: MessageEvent<SeatRequest>) => void) | null = null
  postMessage(message: SeatMessage): void {
    this.received.push(message)
  }
  send(request: SeatRequest): void {
    this.onmessage?.({ data: request } as MessageEvent<SeatRequest>)
  }
}

/** The contract's example of a seat waiting for its opponent. */
const waiting = JSON.parse(
  readFileSync(
    path.resolve(
      import.meta.dirname,
      "../../../../sim/battle-contract/fixtures/host/update-waiting.json",
    ),
    "utf8",
  ),
) as BattleUpdate

const update = (seat: Seat, seq: number): Delivery => ({
  seat,
  message: { ...waiting, viewer: seat, update_seq: seq },
})

/** Records every call and checks that no call starts while another is running. */
class FakeSession implements EngineSession {
  readonly calls: string[] = []
  #running = false
  #seq = 0
  #run(label: string): string {
    expect(this.#running).toBe(false)
    this.#running = true
    this.calls.push(label)
    this.#seq += 1
    const out = JSON.stringify([update("p1", this.#seq), update("p2", this.#seq)])
    this.#running = false
    return out
  }
  start(): string {
    return this.#run("start")
  }
  submit(seat: string, message: string): string {
    return this.#run(`submit ${seat} ${message}`)
  }
  baseline(seat: string): string {
    return this.#run(`baseline ${seat}`)
  }
  question(): undefined {
    return undefined
  }
  consult(): string {
    throw new Error("this match seats no opponent")
  }
}

const options: MatchOptions = {
  decks: [
    { construction: { kind: "class", value: "c" }, main: ["a"], evolve: [] },
    { construction: { kind: "class", value: "c" }, main: ["b"], evolve: [] },
  ],
  control: ["player", "player"],
  max_submissions: 10,
}

function setUp(
  create: (setup: string) => Promise<EngineSession>,
  ports: Partial<Record<Seat, FakePort>>,
  matchOptions: MatchOptions = options,
  validate?: ((message: unknown) => boolean) | Promise<(message: unknown) => boolean>,
) {
  const host = new BattleHost(
    (setup) => create(setup).then((session) => ({ session })),
    (bytes) => bytes.fill(7),
    validate,
  )
  host.init({
    kind: "init",
    options: matchOptions,
    ports: ports as unknown as InitMessage["ports"],
  })
  return host
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

describe("BattleHost", () => {
  it("uses the latest preference for unsent answers and delivers Look before continuing", async () => {
    const p1 = new FakePort()
    const p2 = new FakePort()
    const commands: { seat: string; submit: Submit }[] = []
    const look: Notice = {
      id: "only-p1",
      kind: "look",
      source: null,
      cards: [{ card: { printing_id: "secret", face: 0 }, owner: "p1", position: 0 }],
    }
    const pass = { kind: "quick", option: null } as const
    const ask = (id: string, seq: number, publicProof: boolean, notices: Notice[]): Delivery => ({
      seat: "p1",
      message: {
        ...waiting,
        viewer: "p1",
        board: { kind: "baseline", observation: { ...boardOf(waiting), viewer: "p1" } },
        update_seq: seq,
        notices,
        input: {
          kind: "question",
          question: {
            id,
            actor: "p1",
            purpose: "quick_window",
            use: "quick",
            processing: {
              stage: "quick",
              controller: null,
              actor: "p1",
              source: null,
              subject: null,
              rule: null,
              procedure: null,
              declared: [],
              payments: [],
            },
            shape: { kind: "quick", window: "end_phase", options: [] },
            can_withdraw: false,
            auto_answer: { kind: "unique", answer: pass, public: publicProof },
            assistance: null,
            rules: null,
          },
        },
      },
    })
    const first = ask("q-first", 1, true, [look])
    const following = ask("q-second", 2, false, [])
    const session: EngineSession = {
      start: () => JSON.stringify([first, update("p2", 1)]),
      submit(seat, message) {
        const submit = JSON.parse(message) as Submit
        commands.push({ seat, submit })
        return JSON.stringify([
          {
            seat,
            message: {
              kind: "receipt",
              request_id: submit.request_id,
              result: "applied",
              rejection: null,
            },
          },
          following,
        ])
      },
      baseline: () => JSON.stringify([]),
      question: () => undefined,
      consult: () => "null",
    }
    setUp(() => Promise.resolve(session), { p1, p2 }, options, validateHostMessage)
    p2.send({ kind: "auto_answer", enabled: true })
    await settle()
    expect(commands).toEqual([])
    p1.send({ kind: "auto_answer", enabled: true })
    p1.send({ kind: "auto_answer", enabled: false })
    await settle()
    await settle()
    expect(commands).toEqual([])
    expect(p1.received).toEqual([first.message])
    p1.send({ kind: "auto_answer", enabled: true })
    await settle()
    await settle()
    expect(commands).toEqual([
      {
        seat: "p1",
        submit: {
          kind: "submit",
          request_id: "local-auto-q-first",
          command: { kind: "answer", question_id: "q-first", answer: pass },
        },
      },
    ])
    expect(p1.received).toEqual([
      first.message,
      { kind: "receipt", request_id: "local-auto-q-first", result: "applied", rejection: null },
      following.message,
    ])
    expect(p2.received).toEqual([update("p2", 1).message])
  })

  it("queues requests sent during loading and runs every command in arrival order", async () => {
    const p1 = new FakePort()
    const p2 = new FakePort()
    let session: FakeSession | undefined
    let release: () => void = () => undefined
    const loaded = new Promise<void>((resolve) => {
      release = resolve
    })
    setUp(
      async () => {
        await loaded
        session = new FakeSession()
        return session
      },
      { p1, p2 },
    )
    const submit = {
      kind: "submit" as const,
      request_id: "r1",
      command: { kind: "concede" as const },
    }
    p2.send({ kind: "submit", submit })
    p1.send({ kind: "baseline", request_id: "b1" })
    await settle()
    expect(p1.received).toEqual([])
    release()
    await settle()
    expect(session?.calls).toEqual(["start", `submit p2 ${JSON.stringify(submit)}`, "baseline p1"])
    // Each seat only receives its own deliveries; the baseline reply is announced first.
    expect(p1.received.map((message) => message.kind)).toEqual([
      "update",
      "update",
      "baseline_start",
      "update",
    ])
    expect(p1.received[2]).toEqual({ kind: "baseline_start", request_id: "b1" })
    expect(
      p1.received.every((message) => message.kind !== "update" || message.viewer === "p1"),
    ).toBe(true)
    expect(
      p2.received.every((message) => message.kind === "update" && message.viewer === "p2"),
    ).toBe(true)
  })

  it("draws the seed and first chooser inside the Worker unless fixed", async () => {
    const setups: string[] = []
    const create = (setup: string) => {
      setups.push(setup)
      return Promise.resolve(new FakeSession())
    }
    setUp(create, { p1: new FakePort() })
    setUp(create, { p1: new FakePort() }, { ...options, seed: "fixed", first_chooser: "p2" })
    await settle()
    const [drawn, fixed] = setups.map((setup) => JSON.parse(setup) as Record<string, unknown>)
    expect(drawn).toMatchObject({
      seed: "07".repeat(16),
      first_chooser: "p2",
      control: options.control,
    })
    expect(fixed).toMatchObject({ seed: "fixed", first_chooser: "p2", max_submissions: 10 })
  })

  it("routes nothing to a policy seat, which has no port", async () => {
    const p1 = new FakePort()
    setUp(
      () => Promise.resolve(new FakeSession()),
      { p1 },
      {
        ...options,
        control: ["player", "policy"],
      },
    )
    await settle()
    expect(p1.received).toHaveLength(1)
  })

  it("reports load failures by code only and ignores later requests", async () => {
    for (const [message, code] of [
      ["selection", "selection"],
      ["identity", "identity"],
      ["references", "references"],
      ["format", "format"],
      ["match", "match"],
      ["deck_printing", "engine"],
      ["RuntimeError: unreachable at secret.rs:1", "engine"],
    ] as const) {
      const p1 = new FakePort()
      setUp(() => Promise.reject(new Error(message)), { p1 })
      p1.send({ kind: "baseline", request_id: "b1" })
      await settle()
      expect(p1.received).toEqual([{ kind: "load_error", code }])
    }
  })

  it("sends each deck failure stage only to its submitting seat", async () => {
    for (const detail of [
      "deck_format",
      "deck_printing",
      "selection",
      "references",
      "deck_admission",
    ]) {
      for (const submitter of ["p1", "p2"] as const) {
        const ports = { p1: new FakePort(), p2: new FakePort() }
        const other = submitter === "p1" ? "p2" : "p1"
        const codes = submitter === "p1" ? [detail, "match"] : ["match", detail]
        setUp(() => Promise.reject(new Error(JSON.stringify(codes))), ports)
        ports[other].send({ kind: "baseline", request_id: "after-failed-open" })
        await settle()
        expect(ports[submitter].received).toEqual([{ kind: "load_error", code: detail }])
        expect(ports[other].received).toEqual([{ kind: "load_error", code: "match" }])
      }
    }
  })

  it("stops after an engine trap and tells every seat once", async () => {
    const p1 = new FakePort()
    const p2 = new FakePort()
    const trapping: EngineSession = {
      start: () => "[]",
      submit: () => {
        throw new Error("unreachable")
      },
      baseline: () => "[]",
      question: () => undefined,
      consult: () => "null",
    }
    setUp(() => Promise.resolve(trapping), { p1, p2 })
    p1.send({
      kind: "submit",
      submit: { kind: "submit", request_id: "r", command: { kind: "concede" } },
    })
    p1.send({ kind: "baseline", request_id: "b1" })
    await settle()
    const stopped = { kind: "host_error", format: 2, reason: "projection" }
    expect(p1.received).toEqual([stopped])
    expect(p2.received).toEqual([stopped])
  })

  it("stops both seats on changes that do not follow a board, delivering none of the batch", async () => {
    const p1 = new FakePort()
    const p2 = new FakePort()
    const session = new FakeSession()
    const gap: Delivery[] = [
      {
        seat: "p1",
        message: { kind: "receipt", request_id: "r", result: "applied", rejection: null },
      },
      update("p2", 2),
      {
        seat: "p1",
        message: {
          ...waiting,
          viewer: "p1",
          update_seq: 3,
          board: { kind: "delta", since: 2, changes: { upsert: {}, remove: [], replace: [] } },
        },
      },
    ]
    session.submit = (seat: string, message: string) => {
      session.calls.push(`submit ${seat} ${message}`)
      return JSON.stringify(gap)
    }
    setUp(() => Promise.resolve(session), { p1, p2 })
    const concede = {
      kind: "submit",
      submit: { kind: "submit", request_id: "r", command: { kind: "concede" } },
    } as const
    p1.send(concede)
    await settle()
    p1.send(concede)
    p2.send({ kind: "baseline", request_id: "b1" })
    await settle()
    const stopped = { kind: "host_error", format: 2, reason: "projection" }
    // P1 last held the start's board (seq 1), so a delta since 2 has no base.
    expect(p1.received).toEqual([update("p1", 1).message, stopped])
    expect(p2.received).toEqual([update("p2", 1).message, stopped])
    expect(session.calls).toHaveLength(2)
  })

  it("checks every message, updates included, against the generated contract validator", async () => {
    const receipt = (result: string) =>
      JSON.stringify([
        {
          seat: "p1",
          message: { kind: "receipt", request_id: "r", result, rejection: "invalid_submission" },
        },
      ])
    const run = async (submitted: string) => {
      const p1 = new FakePort()
      const session: EngineSession = {
        start: () => "[]",
        submit: () => submitted,
        baseline: () => "[]",
        question: () => undefined,
        consult: () => "null",
      }
      setUp(() => Promise.resolve(session), { p1 }, options, validateHostMessage)
      p1.send({
        kind: "submit",
        submit: { kind: "submit", request_id: "r", command: { kind: "concede" } },
      })
      p1.send({ kind: "baseline", request_id: "b1" })
      await settle()
      return p1.received
    }
    const stopped = { kind: "host_error", format: 2, reason: "projection" }
    expect(validateHostMessage(stopped)).toBe(true)
    expect(await run(receipt("rejected"))).toEqual([
      { kind: "receipt", request_id: "r", result: "rejected", rejection: "invalid_submission" },
      { kind: "baseline_start", request_id: "b1" },
    ])
    // A result outside the contract is never delivered; interaction stops instead.
    expect(await run(receipt("maybe"))).toEqual([stopped])
    const valid = update("p1", 9)
    expect(await run(JSON.stringify([valid]))).toEqual([
      valid.message,
      { kind: "baseline_start", request_id: "b1" },
    ])
    const advised = { ...valid, message: { ...waiting, advice: ["hint"] } }
    expect(await run(JSON.stringify([advised]))).toEqual([stopped])
  })

  it("queues commands while a lazily imported validator loads, then still validates", async () => {
    const p1 = new FakePort()
    let provide: (validate: (message: unknown) => boolean) => void = () => undefined
    const validator = new Promise<(message: unknown) => boolean>((resolve) => {
      provide = resolve
    })
    const session: EngineSession = {
      start: () => "[]",
      submit: () =>
        JSON.stringify([
          { seat: "p1", message: { kind: "receipt", request_id: "r", result: "maybe" } },
        ]),
      baseline: () => "[]",
      question: () => undefined,
      consult: () => "null",
    }
    setUp(() => Promise.resolve(session), { p1 }, options, validator)
    p1.send({
      kind: "submit",
      submit: { kind: "submit", request_id: "r", command: { kind: "concede" } },
    })
    await settle()
    expect(p1.received).toEqual([])
    provide(validateHostMessage)
    await settle()
    expect(p1.received).toEqual([{ kind: "host_error", format: 2, reason: "projection" }])
  })
})

/** The contract's example of a seat with a question. */
const baseline = JSON.parse(
  readFileSync(
    path.resolve(
      import.meta.dirname,
      "../../../../sim/battle-contract/fixtures/host/update-baseline.json",
    ),
    "utf8",
  ),
) as BattleUpdate

/** `seat` is asked the question `id`, with no proven answer. */
function asked(seat: Seat, id: string, seq: number): Delivery {
  if (baseline.input.kind !== "question") throw new Error("the baseline example asks nothing")
  const question = { ...baseline.input.question, id, actor: seat }
  return {
    seat,
    message: {
      ...baseline,
      viewer: seat,
      board: { kind: "baseline", observation: { ...boardOf(baseline), viewer: seat } },
      update_seq: seq,
      input: { kind: "question", question: { ...question, auto_answer: { kind: "not_unique" } } },
    },
  }
}

const ended = (seat: Seat, seq: number): Delivery => ({
  seat,
  message: {
    ...waiting,
    viewer: seat,
    update_seq: seq,
    input: { kind: "finished", winner: "p2", reason: "concession" },
  },
})

const receiptOf = (seat: Seat, requestId: string, result: string): Delivery =>
  ({
    seat,
    message: {
      kind: "receipt",
      request_id: requestId,
      result,
      rejection: result === "rejected" ? "invalid_submission" : null,
    },
  }) as Delivery

type Consult = { sent: unknown; deliveries: Delivery[] } | null

interface NamedStrategy extends EngineStrategy {
  readonly name: string
}

const named = (name: string): NamedStrategy => ({ name, free: () => undefined })

/** A session whose opponent answers are scripted per consult, in order. */
interface Script {
  start: Delivery[]
  submit?: (submit: Submit) => Delivery[]
  /** A string is sent as it stands, as a trapped or corrupted engine might return it. */
  consults: ((requestId: string) => Consult | string)[]
}

class Scripted implements EngineSession {
  readonly calls: string[] = []
  readonly script: Script
  /** Each seat's open question as the scripted updates state it; a strategy seat is asked, not told. */
  readonly #asked = new Map<string, string>()
  constructor(script: Script) {
    this.script = script
  }
  #track(deliveries: Delivery[]): Delivery[] {
    for (const { seat, message } of deliveries) {
      if (message.kind !== "update") continue
      if (message.input.kind === "question") this.#asked.set(seat, message.input.question.id)
      else this.#asked.delete(seat)
    }
    return deliveries
  }
  start(): string {
    this.calls.push("start")
    return JSON.stringify(this.#track(this.script.start))
  }
  submit(seat: string, message: string): string {
    const submit = JSON.parse(message) as Submit
    this.calls.push(`submit ${seat} ${submit.command.kind}`)
    return JSON.stringify(this.#track(this.script.submit?.(submit) ?? []))
  }
  question(seat: string): string | undefined {
    return this.#asked.get(seat)
  }
  baseline(): string {
    return "[]"
  }
  consult(seat: string, requestId: string, strategy: EngineStrategy): string {
    this.calls.push(`consult ${seat} ${(strategy as NamedStrategy).name}`)
    const next = this.script.consults.shift()
    if (next === undefined) throw new Error("an unscripted consult")
    const told = next(requestId)
    if (typeof told === "string") return told
    if (told !== null) this.#track(told.deliveries)
    return JSON.stringify(told)
  }
}

const opponentOptions: MatchOptions = {
  ...options,
  opponent: { seat: "p2", strategy: { kind: "lookahead", budget: { edges: 1_000 } }, seed: "42" },
}

function seatOpponent(
  session: EngineSession,
  ports: Partial<Record<Seat, FakePort>>,
  consults?: number,
  matchOptions: MatchOptions = opponentOptions,
) {
  const seated: unknown[] = []
  const host = new BattleHost(
    (setup, opponent) => {
      seated.push({ setup, opponent })
      return Promise.resolve({
        session,
        opponent: { chosen: named("chosen"), basic: named("basic") },
      })
    },
    (bytes) => bytes.fill(7),
    undefined,
    consults,
  )
  host.init({
    kind: "init",
    options: matchOptions,
    ports: ports as unknown as InitMessage["ports"],
  })
  return seated
}

/** Settle Worker tasks until the queue and its timers go quiet. */
async function drain() {
  for (let round = 0; round < 8; round += 1) await settle()
}

const thinking = (think: number) => ({ kind: "opponent", state: "thinking", think })
const idle = (think: number) => ({ kind: "opponent", state: "idle", think })
const applied = (requestId: string, ...after: Delivery[]): Consult => ({
  sent: { kind: "answer", question_id: "p2-q1", answer: { kind: "end_main_phase" } },
  deliveries: [receiptOf("p2", requestId, "applied"), ...after],
})

describe("BattleHost opponent seat", () => {
  it("thinks only after the player's update is out, when the opponent is asked first", async () => {
    const p1 = new FakePort()
    const session = new Scripted({
      start: [update("p1", 1), asked("p2", "p2-q1", 1)],
      consults: [(id) => applied(id, asked("p1", "p1-q1", 2), update("p2", 2))],
    })
    seatOpponent(session, { p1 })
    await drain()
    expect(session.calls).toEqual(["start", "consult p2 chosen"])
    expect(p1.received).toEqual([
      update("p1", 1).message,
      thinking(1),
      asked("p1", "p1-q1", 2).message,
      idle(1),
    ])
  })

  it("thinks after the player's answer is delivered, when the player is asked first", async () => {
    const p1 = new FakePort()
    const session = new Scripted({
      start: [asked("p1", "p1-q1", 1), update("p2", 1)],
      submit: (submit) => [
        receiptOf("p1", submit.request_id, "applied"),
        update("p1", 2),
        asked("p2", "p2-q1", 2),
      ],
      consults: [(id) => applied(id, asked("p1", "p1-q2", 3), update("p2", 3))],
    })
    seatOpponent(session, { p1 })
    await drain()
    expect(session.calls).toEqual(["start"])
    p1.send({
      kind: "submit",
      submit: { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } },
    })
    await drain()
    expect(session.calls).toEqual(["start", "submit p1 concede", "consult p2 chosen"])
    expect(p1.received).toEqual([
      asked("p1", "p1-q1", 1).message,
      receiptOf("p1", "p1-c1", "applied").message,
      update("p1", 2).message,
      thinking(1),
      asked("p1", "p1-q2", 3).message,
      idle(1),
    ])
  })

  it("never consults for a concession queued before the think", async () => {
    const p1 = new FakePort()
    const session = new Scripted({
      start: [update("p1", 1), asked("p2", "p2-q1", 1)],
      submit: (submit) => [
        receiptOf("p1", submit.request_id, "applied"),
        ended("p1", 2),
        ended("p2", 2),
      ],
      consults: [],
    })
    seatOpponent(session, { p1 })
    p1.send({
      kind: "submit",
      submit: { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } },
    })
    await drain()
    expect(session.calls).toEqual(["start", "submit p1 concede"])
    expect(p1.received).toEqual([
      update("p1", 1).message,
      thinking(1),
      receiptOf("p1", "p1-c1", "applied").message,
      ended("p1", 2).message,
      idle(1),
    ])
  })

  it("runs a concession sent during a think after it, and the official result stands", async () => {
    const p1 = new FakePort()
    const session = new Scripted({
      start: [update("p1", 1), asked("p2", "p2-q1", 1)],
      submit: (submit) => [receiptOf("p1", submit.request_id, "rejected")],
      consults: [
        (id) => {
          // The player concedes while the opponent thinks; the Worker is busy until it returns.
          p1.send({
            kind: "submit",
            submit: { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } },
          })
          return applied(id, ended("p1", 2), ended("p2", 2))
        },
      ],
    })
    seatOpponent(session, { p1 })
    await drain()
    expect(session.calls).toEqual(["start", "consult p2 chosen", "submit p1 concede"])
    expect(p1.received).toEqual([
      update("p1", 1).message,
      thinking(1),
      ended("p1", 2).message,
      idle(1),
      receiptOf("p1", "p1-c1", "rejected").message,
    ])
  })

  it("does not retry a reverted or cancelled answer, and thinks again on the new question", async () => {
    for (const result of ["reverted", "cancelled"]) {
      const p1 = new FakePort()
      const session = new Scripted({
        start: [update("p1", 1), asked("p2", "p2-q1", 1)],
        consults: [
          (id) => ({
            sent: null,
            deliveries: [receiptOf("p2", id, result), update("p1", 2), asked("p2", "p2-q2", 2)],
          }),
          (id) => applied(id, asked("p1", "p1-q1", 3), update("p2", 3)),
        ],
      })
      seatOpponent(session, { p1 })
      await drain()
      expect(session.calls).toEqual(["start", "consult p2 chosen", "consult p2 chosen"])
      // The earlier think ends before the next begins, whatever arrives in between.
      expect(p1.received).toEqual([
        update("p1", 1).message,
        thinking(1),
        update("p1", 2).message,
        idle(1),
        thinking(2),
        asked("p1", "p1-q1", 3).message,
        idle(2),
      ])
    }
  })

  it("falls back on the basic policy once for a question still open, then stops", async () => {
    const rejected = (id: string): Consult => ({
      sent: { kind: "answer" },
      deliveries: [receiptOf("p2", id, "rejected")],
    })
    for (const [first, second, stopped] of [
      [() => null, (id: string) => applied(id, update("p2", 2)), false],
      [rejected, (id: string) => applied(id, update("p2", 2)), false],
      [() => null, () => null, true],
      [rejected, rejected, true],
    ] as const) {
      const p1 = new FakePort()
      const session = new Scripted({
        start: [update("p1", 1), asked("p2", "p2-q1", 1)],
        consults: [first, second],
      })
      seatOpponent(session, { p1 })
      await drain()
      expect(session.calls).toEqual(["start", "consult p2 chosen", "consult p2 basic"])
      expect(p1.received).toEqual([
        update("p1", 1).message,
        thinking(1),
        stopped ? { kind: "host_error", format: 2, reason: "budget" } : idle(1),
      ])
    }
  })

  it("keeps its own consult budget, retries included, and ends normally on the last consult", async () => {
    const budget = { kind: "host_error", format: 2, reason: "budget" }
    const run = async (consults: number, script: ((requestId: string) => Consult)[]) => {
      const p1 = new FakePort()
      const session = new Scripted({
        start: [update("p1", 1), asked("p2", "p2-q1", 1)],
        // Player commands never refill the opponent's budget.
        submit: (submit) => [receiptOf("p1", submit.request_id, "rejected")],
        consults: script,
      })
      seatOpponent(session, { p1 }, consults)
      p1.send({
        kind: "submit",
        submit: { kind: "submit", request_id: "p1-c1", command: { kind: "concede" } },
      })
      await drain()
      return [session.calls.filter((call) => call.startsWith("consult")).length, p1.received]
    }
    expect(await run(1, [(id) => applied(id, ended("p1", 2), ended("p2", 2))])).toEqual([
      1,
      [
        update("p1", 1).message,
        thinking(1),
        receiptOf("p1", "p1-c1", "rejected").message,
        ended("p1", 2).message,
        idle(1),
      ],
    ])
    expect(await run(1, [(id) => applied(id, update("p1", 2), asked("p2", "p2-q2", 2))])).toEqual([
      1,
      [
        update("p1", 1).message,
        thinking(1),
        receiptOf("p1", "p1-c1", "rejected").message,
        update("p1", 2).message,
        idle(1),
        thinking(2),
        budget,
      ],
    ])
    expect(await run(1, [() => null])).toEqual([
      1,
      [update("p1", 1).message, thinking(1), receiptOf("p1", "p1-c1", "rejected").message, budget],
    ])
  })

  it("forwards none of the opponent's own deliveries, what it sent or why it failed", async () => {
    const secret = "secret-hand-card-77"
    const leaks = (received: SeatMessage[]) => JSON.stringify(received).includes(secret)
    const p1 = new FakePort()
    const p2 = new FakePort()
    const private2 = asked("p2", `p2-q1-${secret}`, 1)
    const session = new Scripted({
      start: [update("p1", 1), private2],
      consults: [
        (id) => ({
          sent: { kind: "answer", question_id: secret },
          deliveries: [receiptOf("p2", id, "applied"), update("p1", 2), asked("p2", secret, 2)],
        }),
        () => {
          throw new Error(`unreachable: ${secret}`)
        },
      ],
    })
    // A port offered for the opponent seat is never used.
    seatOpponent(session, { p1, p2 })
    await drain()
    expect(session.calls).toHaveLength(3)
    expect(p1.received).toEqual([
      update("p1", 1).message,
      thinking(1),
      update("p1", 2).message,
      idle(1),
      thinking(2),
      { kind: "host_error", format: 2, reason: "projection" },
    ])
    expect(p2.received).toEqual([])
    expect(leaks(p1.received)).toBe(false)

    for (const output of [
      `{"sent": "${secret}"`,
      JSON.stringify({ sent: secret, deliveries: [receiptOf("p2", secret, "rejected")] }),
    ]) {
      const garbled = new FakePort()
      seatOpponent(
        new Scripted({
          start: [update("p1", 1), asked("p2", "p2-q1", 1)],
          consults: [() => output],
        }),
        { p1: garbled },
      )
      await drain()
      expect(garbled.received).toEqual([
        update("p1", 1).message,
        thinking(1),
        { kind: "host_error", format: 2, reason: "projection" },
      ])
      expect(leaks(garbled.received)).toBe(false)
    }
  })

  it("seats the opponent with its own seed, budget and the public lists in seat order", async () => {
    const start = { start: [update("p1", 1)], consults: [] }
    const fixed = seatOpponent(new Scripted(start), { p1: new FakePort() })
    const drawn = seatOpponent(new Scripted(start), { p1: new FakePort() }, undefined, {
      ...opponentOptions,
      opponent: { seat: "p1", strategy: { kind: "random" } },
    })
    await drain()
    const decks = JSON.stringify(options.decks)
    const seatedAs = (calls: unknown[]) =>
      calls.map((call) => {
        const { setup, opponent } = call as { setup: string; opponent: unknown }
        return { setup: JSON.parse(setup) as unknown, opponent, text: setup }
      })
    const [fixedCall] = seatedAs(fixed)
    expect(seatedAs(fixed)).toHaveLength(1)
    // The strategy's own seed never reaches the engine's setup.
    expect(fixedCall?.text).not.toContain("42")
    expect(fixedCall).toMatchObject({
      setup: { control: ["player", "strategy"] },
      opponent: { seat: "p2", kind: "lookahead", budget: '{"edges":1000}', seed: 42n, decks },
    })
    expect(seatedAs(drawn)).toEqual([
      {
        setup: expect.objectContaining({
          seed: "07".repeat(16),
          control: ["strategy", "player"],
        }) as unknown,
        opponent: { seat: "p1", kind: "random", budget: "{}", seed: 0x0707070707070707n, decks },
        text: expect.any(String) as unknown,
      },
    ])
  })

  it("refuses a policy seat or an invalid fixed strategy seed before loading", async () => {
    const badSeeds = ["0x7", "-1", "18446744073709551616"]
    for (const matchOptions of [
      { ...opponentOptions, control: ["player", "policy"] } satisfies MatchOptions,
      ...badSeeds.map((seed): MatchOptions => ({
        ...opponentOptions,
        opponent: { seat: "p2", strategy: { kind: "random" }, seed },
      })),
    ]) {
      const p1 = new FakePort()
      const seated = seatOpponent(
        new Scripted({ start: [], consults: [] }),
        { p1 },
        undefined,
        matchOptions,
      )
      await drain()
      expect(seated).toEqual([])
      expect(p1.received).toEqual([{ kind: "load_error", code: "format" }])
    }
  })
})
