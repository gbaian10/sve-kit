// Local-battle messages. Every host message is the generated battle contract's `HostMessage`;
// only the Worker init, the port requests and the local wrappers below are local.
import type {
  BattleUpdate,
  CardRef,
  Command,
  HostMessage,
  Receipt,
  Region,
  Seat,
  Submit,
} from "../contract"

export type { BattleUpdate, Command, Receipt, Seat }
export const SEATS: readonly Seat[] = ["p1", "p2"]
type Control = "player" | "policy"

export interface Delivery {
  seat: Seat
  message: HostMessage
}

interface DeckSetup {
  construction: { kind: "class" | "title"; value: string }
  main: string[]
  evolve: string[]
}

/** The engine roster's strategies a local opponent can be seated with. */
export type StrategyKind = "basic" | "random" | "lookahead"

/** Limits lowered below a strategy's own; only `lookahead` has any. */
interface StrategyBudget {
  edges?: number
  candidates?: number
}

/**
 * A seat the Worker answers by consulting a strategy. Its control here is `player` and it has no
 * port: the main thread never hears from it. The Worker seats it in the engine as a `strategy`
 * seat. The strategy's seed is drawn inside the Worker, apart from the match seed, unless a test
 * fixes it (a decimal u64).
 */
interface OpponentOptions {
  seat: Seat
  strategy: { kind: StrategyKind; budget?: StrategyBudget }
  seed?: string
}

/** The seed and first chooser are drawn inside the Worker unless a test fixes them. */
export interface MatchOptions {
  decks: [DeckSetup, DeckSetup]
  control: [Control, Control]
  max_submissions: number
  seed?: string
  first_chooser?: Seat
  opponent?: OpponentOptions
}

export interface BattleBuild {
  readonly manifest: string
  readonly region: Region
  readonly programs: {
    readonly key: string
    readonly path: string
    readonly sha256: string
    readonly bytes: number
  }
  readonly leaders: Readonly<Record<Seat, CardRef>>
  readonly options: MatchOptions
}

export const SHARED_LOAD_ERROR_CODES = [
  "format",
  "selection",
  "identity",
  "references",
  "match",
  "engine",
] as const
export const LOAD_ERROR_CODES = [
  ...SHARED_LOAD_ERROR_CODES,
  "deck_format",
  "deck_printing",
  "deck_admission",
] as const
export type LoadErrorCode = (typeof LOAD_ERROR_CODES)[number]

/** Main thread → Worker, once; one transferred port per player seat. */
export interface InitMessage {
  kind: "init"
  options: MatchOptions
  ports: Partial<Record<Seat, MessagePort>>
}

/** Seat port → Worker. */
export type SeatRequest =
  | { kind: "submit"; submit: Submit }
  | { kind: "baseline"; request_id: string }
  | { kind: "auto_answer"; enabled: boolean }

/**
 * What the Worker's opponent is doing, numbered per think. `idle` ends only the think with its own
 * number; it carries nothing of what the think considered or sent.
 */
interface OpponentMessage {
  kind: "opponent"
  state: "thinking" | "idle"
  think: number
}

/**
 * Worker → seat port. `baseline_start` precedes the deliveries answering that baseline request,
 * so the receiver can tell them from updates already queued on the port.
 */
export type SeatMessage =
  | HostMessage
  | OpponentMessage
  | { kind: "load_error"; code: LoadErrorCode }
  | { kind: "baseline_start"; request_id: string }
