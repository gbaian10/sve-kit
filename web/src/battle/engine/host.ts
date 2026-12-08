// Worker-side host: one engine session, one ordered queue for every command from both seats.
import { SeatBoard } from "../board"
import type { Answer, Receipt, Submit } from "../contract"
import type {
  Delivery,
  InitMessage,
  LoadErrorCode,
  Seat,
  SeatMessage,
  SeatRequest,
  StrategyKind,
} from "./protocol"
import { LOAD_ERROR_CODES, SEATS, SHARED_LOAD_ERROR_CODES } from "./protocol"

/** A wasm-bindgen `SeatStrategy`: opaque to the host, which only hands it back to the session. */
export interface EngineStrategy {
  free(): void
}

/** The wasm-bindgen `Session`; every call is synchronous. */
export interface EngineSession {
  start(): string
  submit(seat: string, message: string): string
  baseline(seat: string): string
  /** The id of the question the named seat may answer now; a strategy seat is sent no updates. */
  question(seat: string): string | undefined
  /** `{sent, deliveries}` as JSON, or `null` when the strategy had no answer and nothing was sent. */
  consult(seat: string, request_id: string, strategy: EngineStrategy): string
}

/** What the Worker seats its opponent with; every field is already in the engine's terms. */
interface SeatedOpponent {
  seat: Seat
  kind: StrategyKind
  /** The budget as a JSON object. */
  budget: string
  /** The strategy's own seed, never the match seed. */
  seed: bigint
  /** The setup's decks in seat order, `[P1, P2]`: the public lists a supposing kind assumes. */
  decks: string
}

/** A started match and, with an opponent, its strategy and the basic policy it falls back on. */
interface EngineMatch {
  session: EngineSession
  opponent?: { chosen: EngineStrategy; basic: EngineStrategy }
}

/** Loads the engine and the match inputs it was built with, then starts from the setup. */
export type CreateSession = (
  setup: string,
  opponent: SeatedOpponent | undefined,
) => Promise<EngineMatch>

/** Consults one match may make for its opponent, retries included; never reset. */
const OPPONENT_CONSULTS = 100_000

type Random = (bytes: Uint8Array<ArrayBuffer>) => Uint8Array<ArrayBuffer>
type ProvenAnswer = { id: string; answer: Answer }

/** Checks a contract message before it leaves the Worker; dev builds and tests pass the generated validator. */
export type ValidateContract = (message: unknown) => boolean

export interface SeatPort {
  postMessage(message: SeatMessage): void
  onmessage: ((event: MessageEvent<SeatRequest>) => void) | null
}

function isLoadCode(value: unknown): value is LoadErrorCode {
  return LOAD_ERROR_CODES.some((code) => code === value)
}

function loadCodes(error: unknown): Readonly<Record<Seat, LoadErrorCode>> {
  const message = error instanceof Error ? error.message : ""
  const shared = SHARED_LOAD_ERROR_CODES.find((code) => code === message)
  if (shared !== undefined) return { p1: shared, p2: shared }
  try {
    const codes: unknown = JSON.parse(message)
    if (Array.isArray(codes) && codes.length === 2) {
      const p1: unknown = codes[0]
      const p2: unknown = codes[1]
      if (isLoadCode(p1) && isLoadCode(p2)) return { p1, p2 }
    }
  } catch {
    // Unknown exceptions have no authorized stage code.
  }
  return { p1: "engine", p2: "engine" }
}

function randomSeed(random: Random): string {
  return Array.from(random(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join(
    "",
  )
}

function strategySeed(random: Random): bigint {
  return random(new Uint8Array(8)).reduce((seed, byte) => (seed << 8n) | BigInt(byte), 0n)
}

function fixedSeed(text: unknown): bigint {
  if (typeof text !== "string" || !/^\d{1,20}$/.test(text)) throw new Error("format")
  const seed = BigInt(text)
  // WebAssembly would wrap a larger BigInt to a different seed.
  if (seed >= 2n ** 64n) throw new Error("format")
  return seed
}

interface Think {
  readonly think: number
  readonly question: string
  done: boolean
}

function findReceipt(deliveries: Delivery[], seat: Seat, requestId: string): Receipt | undefined {
  for (const { seat: to, message } of deliveries) {
    if (to === seat && message.kind === "receipt" && message.request_id === requestId)
      return message
  }
}

export class BattleHost {
  readonly #create: CreateSession
  readonly #random: Random
  readonly #validator: ValidateContract | Promise<ValidateContract | undefined> | undefined
  #validate: ValidateContract | undefined
  readonly #ports = new Map<Seat, SeatPort>()
  readonly #boards = new Map<Seat, SeatBoard>()
  #queue: Promise<void> = Promise.resolve()
  #session: EngineSession | undefined
  #stopped = false
  readonly #enabled = new Set<Seat>()
  readonly #answers = new Map<Seat, ProvenAnswer>()
  readonly #attempted = new Map<Seat, string>()
  #scheduled = false
  #limit = 0
  #remaining = 0
  /** The opponent seat and its strategies, once the match has started. */
  #opponent: { seat: Seat; chosen: EngineStrategy; basic: EngineStrategy } | undefined
  /** The opponent's open question as the session last stated it. */
  #opponentAsked: string | undefined
  /** The last question a think was scheduled for; a question is thought about once. */
  #planned: string | undefined
  #thinks = 0
  #active: Think | undefined
  #consults: number

  constructor(
    create: CreateSession,
    random: Random = (bytes) => crypto.getRandomValues(bytes),
    validate?: ValidateContract | Promise<ValidateContract | undefined>,
    consults = OPPONENT_CONSULTS,
  ) {
    this.#create = create
    this.#random = random
    this.#validator = validate
    this.#consults = consults
  }

  init({ options, ports }: InitMessage): void {
    this.#limit = options.max_submissions
    this.#remaining = this.#limit
    const opponent = options.opponent
    for (const seat of SEATS) {
      const port: SeatPort | undefined = ports[seat]
      // The opponent seat is answered here; nothing from the main thread speaks for it.
      if (port === undefined || seat === opponent?.seat) continue
      this.#ports.set(seat, port)
      // Requests that arrive while the engine loads wait in the same queue.
      port.onmessage = (event) => {
        this.#enqueue(() => {
          this.#handle(seat, event.data)
        })
      }
    }
    const first = this.#random(new Uint8Array(1))[0] ?? 0
    const firstChooser = options.first_chooser ?? (first % 2 === 0 ? "p1" : "p2")
    const seed = options.seed ?? randomSeed(this.#random)
    this.#enqueue(async () => {
      try {
        // A validator still loading delays the engine like any other load step; commands keep queueing.
        this.#validate = await this.#validator
        const seated: SeatedOpponent | undefined = opponent && {
          seat: opponent.seat,
          kind: opponent.strategy.kind,
          budget: JSON.stringify(opponent.strategy.budget ?? {}),
          seed: opponent.seed === undefined ? strategySeed(this.#random) : fixedSeed(opponent.seed),
          decks: JSON.stringify(options.decks),
        }
        if (seated !== undefined && options.control[SEATS.indexOf(seated.seat)] !== "player") {
          throw new Error("format")
        }
        const setup = JSON.stringify({
          decks: options.decks,
          first_chooser: firstChooser,
          seed,
          // The opponent becomes a strategy seat, sent no board or events; any other control
          // goes to the engine as given, which refuses a malformed one.
          control:
            seated === undefined
              ? options.control
              : options.control.map((control, index) =>
                  SEATS[index] === seated.seat ? "strategy" : control,
                ),
          max_submissions: options.max_submissions,
        })
        const started = await this.#create(setup, seated)
        if (seated !== undefined) {
          if (started.opponent === undefined) throw new Error("engine")
          this.#opponent = { seat: seated.seat, ...started.opponent }
        }
        this.#session = started.session
      } catch (error) {
        this.#stopped = true
        const codes = loadCodes(error)
        for (const [seat, port] of this.#ports) {
          port.postMessage({ kind: "load_error", code: codes[seat] })
        }
        return
      }
      this.#call((session) => session.start())
    })
  }

  #enqueue(task: () => void | Promise<void>): void {
    // One task at a time, in arrival order; an unexpected failure stops the host, not the queue.
    this.#queue = this.#queue.then(task).catch(() => {
      this.#fail()
    })
  }

  #handle(seat: Seat, request: SeatRequest): void {
    if (this.#stopped || this.#session === undefined) return
    switch (request.kind) {
      case "submit":
        this.#remaining = this.#limit
        this.#call((session) => session.submit(seat, JSON.stringify(request.submit)))
        break
      case "baseline":
        this.#ports
          .get(seat)
          ?.postMessage({ kind: "baseline_start", request_id: request.request_id })
        this.#call((session) => session.baseline(seat))
        break
      case "auto_answer":
        if (request.enabled) this.#enabled.add(seat)
        else this.#enabled.delete(seat)
        this.#scheduleAutomatic()
        break
    }
  }

  #call(run: (session: EngineSession) => string): Delivery[] {
    const session = this.#session
    if (this.#stopped || session === undefined) return []
    let deliveries: Delivery[]
    try {
      deliveries = JSON.parse(run(session)) as Delivery[]
    } catch {
      // A trapped WebAssembly instance cannot be trusted again.
      this.#fail()
      return []
    }
    return this.#deliver(deliveries) ? deliveries : []
  }

  /** Route one batch of deliveries; false when the batch stopped the host as invalid. */
  #deliver(deliveries: Delivery[]): boolean {
    // Every delivery is a contract message, updates included.
    const invalid = deliveries.some(({ message }) => this.#validate?.(message) === false)
    if (invalid) {
      this.#fail()
      return false
    }
    const opponent = this.#opponent?.seat
    // Each port gets its seat's board whole: the Worker applies the changes the engine sent.
    let outgoing: Delivery[]
    try {
      outgoing = deliveries.map((delivery) =>
        delivery.seat !== opponent && delivery.message.kind === "update"
          ? { seat: delivery.seat, message: this.#board(delivery.seat).resolve(delivery.message) }
          : delivery,
      )
    } catch {
      // Changes that do not follow the board a seat holds are a bug: interaction stops.
      this.#fail()
      return false
    }
    for (const { message } of outgoing) {
      if (message.kind === "host_error") this.#stopped = true
    }
    // The opponent's strategy seat is sent no updates; its open question is asked for instead.
    if (opponent !== undefined) this.#opponentAsked = this.#session?.question(opponent)
    for (const { seat, message } of outgoing) {
      if (seat === opponent) continue
      if (message.kind === "update") {
        this.#answers.delete(seat)
        if (message.input.kind === "question") {
          const { id, purpose, auto_answer: proof } = message.input.question
          if (purpose !== "main_action" && proof.kind === "unique" && proof.public) {
            this.#answers.set(seat, { id, answer: proof.answer })
          }
        }
      }
      this.#ports.get(seat)?.postMessage(message)
    }
    this.#settleOpponent()
    this.#scheduleAutomatic()
    return true
  }

  #board(seat: Seat): SeatBoard {
    let board = this.#boards.get(seat)
    if (board === undefined) {
      board = new SeatBoard()
      this.#boards.set(seat, board)
    }
    return board
  }

  #settleOpponent(): void {
    if (this.#opponent === undefined) return
    const active = this.#active
    if (active !== undefined) {
      if (!active.done) return
      this.#active = undefined
      if (!this.#stopped) this.#broadcast({ kind: "opponent", state: "idle", think: active.think })
    }
    const question = this.#opponentAsked
    if (this.#stopped || question === undefined || question === this.#planned) return
    this.#planned = question
    this.#thinks += 1
    const think: Think = { think: this.#thinks, question, done: false }
    this.#active = think
    this.#broadcast({ kind: "opponent", state: "thinking", think: think.think })
    // A Worker task boundary first, so a command already posted (a concession) runs before it.
    setTimeout(() => {
      this.#enqueue(() => {
        this.#think(think)
      })
    }, 0)
  }

  #think(think: Think): void {
    try {
      const opponent = this.#opponent
      // A concession, the end or another question since it was scheduled: nothing to answer.
      if (opponent === undefined || !this.#asked(think.question)) return
      if (this.#consult(opponent.chosen, `local-ai-${String(think.think)}`)) return
      // No answer, or one refused, for a question still open: the basic policy answers once.
      if (!this.#asked(think.question)) return
      if (!this.#consult(opponent.basic, `local-ai-${String(think.think)}-basic`)) {
        this.#fail("budget")
      }
    } finally {
      think.done = true
      this.#settleOpponent()
    }
  }

  #asked(question: string): boolean {
    return !this.#stopped && this.#session !== undefined && this.#opponentAsked === question
  }

  /** False only for an absent or rejected answer, which may warrant a retry. */
  #consult(strategy: EngineStrategy, requestId: string): boolean {
    const session = this.#session
    const seat = this.#opponent?.seat
    if (session === undefined || seat === undefined) return true
    if (this.#consults <= 0) {
      this.#fail("budget")
      return true
    }
    this.#consults -= 1
    try {
      const consulted = JSON.parse(session.consult(seat, requestId, strategy)) as {
        deliveries: Delivery[]
      } | null
      if (consulted === null) return false
      const { deliveries } = consulted
      if (!this.#deliver(deliveries) || this.#stopped) return true
      const receipt = findReceipt(deliveries, seat, requestId)
      if (receipt !== undefined) return receipt.result !== "rejected"
      if (this.#opponentAsked === undefined) return true
    } catch {
      // A trap or malformed output may carry opponent data.
    }
    this.#fail()
    return true
  }

  #automatic(): [Seat, ProvenAnswer] | undefined {
    if (this.#stopped) return undefined
    for (const [seat, proof] of this.#answers) {
      if (this.#enabled.has(seat) && this.#attempted.get(seat) !== proof.id) {
        return [seat, proof]
      }
    }
    return undefined
  }

  #scheduleAutomatic(): void {
    if (this.#scheduled || this.#automatic() === undefined) return
    this.#scheduled = true
    // Leave a Worker task boundary between answers so a queued preference or player command can win.
    setTimeout(() => {
      this.#enqueue(() => {
        this.#scheduled = false
        this.#advanceAutomatic()
      })
    }, 0)
  }

  #advanceAutomatic(): void {
    const next = this.#automatic()
    if (next === undefined) return
    if (this.#remaining <= 0) {
      this.#fail("budget")
      return
    }
    const [seat, { id, answer }] = next
    const submit: Submit = {
      kind: "submit",
      request_id: `local-auto-${id}`,
      command: { kind: "answer", question_id: id, answer },
    }
    this.#attempted.set(seat, id)
    this.#remaining -= 1
    const deliveries = this.#call((session) => session.submit(seat, JSON.stringify(submit)))
    const receipt = findReceipt(deliveries, seat, submit.request_id)
    const current = this.#answers.get(seat)
    if (receipt !== undefined && receipt.result !== "applied" && current !== undefined) {
      this.#attempted.set(seat, current.id)
    }
  }

  #fail(reason: "projection" | "budget" = "projection"): void {
    if (this.#stopped) return
    this.#stopped = true
    this.#broadcast({ kind: "host_error", format: 2, reason })
  }

  #broadcast(message: SeatMessage): void {
    for (const port of this.#ports.values()) port.postMessage(message)
  }
}
