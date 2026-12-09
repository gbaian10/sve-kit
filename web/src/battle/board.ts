// A seat's board as its ordered updates rebuild it: the contract's baseline-plus-changes rule,
// applied mechanically. Mirrors `SeatBoard` in sim/battle-contract; it knows no game rule.
import type { BattleObservation, BattleUpdate, BoardChanges, PlayerView, Section } from "./contract"

/** Changes that do not follow the board held: a bug or a lost update, never repaired by guessing. */
class BoardMismatch extends Error {
  constructor() {
    super("board changes do not apply to the board held")
    this.name = "BoardMismatch"
  }
}

/** The complete board of an update that delivers it whole, as every update past the Worker does. */
export function boardOf(update: BattleUpdate): BattleObservation {
  if (update.board.kind !== "baseline") throw new BoardMismatch()
  return update.board.observation
}

/** `board` with `changes` applied; unchanged parts are shared, never copied. */
function applyChanges(board: BattleObservation, changes: BoardChanges): BattleObservation {
  const upserts = Object.entries(changes.upsert)
  let objects = board.objects
  if (changes.remove.length > 0 || upserts.length > 0) {
    objects = { ...board.objects }
    for (const handle of changes.remove) {
      // Own keys only, as in Rust's map: an inherited name such as `constructor` is not on the board.
      if (!Object.hasOwn(objects, handle)) throw new BoardMismatch()
      // The handle is a key of this fresh copy only.
      // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
      delete objects[handle]
    }
    // Defined, not assigned: a handle such as `__proto__` stays a plain key, as in Rust's map.
    for (const [handle, view] of upserts)
      Object.defineProperty(objects, handle, {
        value: view,
        writable: true,
        enumerable: true,
        configurable: true,
      })
  }
  const next: BattleObservation = { ...board, objects }
  for (const section of changes.replace) replace(next, section)
  return next
}

function replace(board: BattleObservation, section: Section): void {
  switch (section.section) {
    case "turn":
      board.turn = section.value
      break
    case "attack":
      board.attack = section.value
      break
    case "player": {
      const seat = section.value.seat
      const index = board.players.findIndex((player) => player.seat === seat)
      if (index < 0) throw new BoardMismatch()
      const players: [PlayerView, PlayerView] = [...board.players]
      players[index] = section.value
      board.players = players
      break
    }
    case "relationships":
      board.relationships = section.value
      break
    case "processing":
      board.processing = section.value
      break
    case "costs":
      board.costs = section.value
      break
    case "pending":
      board.pending = section.value
      break
    case "history":
      board.history = section.value
      break
    case "remembered":
      board.remembered = section.value
      break
    default:
      // The release Worker skips schema validation: an unknown section must still stop.
      throw new BoardMismatch()
  }
}

/** One seat's board: take in its updates in order and get each back with its board whole. */
export class SeatBoard {
  #held: { seq: number; board: BattleObservation } | undefined

  /** `update` with its board whole; a delta must follow the last update taken in. */
  resolve(update: BattleUpdate): BattleUpdate {
    const delivered = update.board
    const held = this.#held
    this.#held = undefined
    let board: BattleObservation
    switch (delivered.kind) {
      case "baseline":
        board = delivered.observation
        break
      case "delta":
        if (held?.seq !== delivered.since || held.board.viewer !== update.viewer)
          throw new BoardMismatch()
        board = applyChanges(held.board, delivered.changes)
        break
      default:
        throw new BoardMismatch()
    }
    this.#held = { seq: update.update_seq, board }
    return { ...update, board: { kind: "baseline", observation: board } }
  }
}
