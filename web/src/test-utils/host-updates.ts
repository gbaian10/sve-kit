// Updates as the host sends them, worked out apart from the code that rebuilds boards, so tests
// can deliver real changes and compare the result with the whole board they expect.
import { boardOf } from "../battle/board"
import type {
  BattleObservation,
  BattleUpdate,
  BoardChanges,
  EventBody,
  Section,
} from "../battle/contract"

/** Every section of a board in one fixed order, each seat's player section included. */
function sectionsOf(board: BattleObservation): Section[] {
  return [
    { section: "turn", value: board.turn },
    { section: "attack", value: board.attack },
    ...board.players.map((value): Section => ({ section: "player", value })),
    { section: "relationships", value: board.relationships },
    { section: "processing", value: board.processing },
    { section: "costs", value: board.costs },
    { section: "pending", value: board.pending },
    { section: "history", value: board.history },
    { section: "remembered", value: board.remembered },
  ]
}

function changesBetween(before: BattleObservation, after: BattleObservation): BoardChanges {
  const same = (left: unknown, right: unknown) => JSON.stringify(left) === JSON.stringify(right)
  const old = sectionsOf(before)
  return {
    upsert: Object.fromEntries(
      Object.entries(after.objects).filter(([handle, view]) => !same(before.objects[handle], view)),
    ),
    remove: Object.keys(before.objects)
      .filter((handle) => !Object.hasOwn(after.objects, handle))
      .sort(),
    replace: sectionsOf(after).filter((section, at) => !same(section, old[at])),
  }
}

/** `next` as the host sends it after `previous`: only what changed in between. */
export function deltaTo(previous: BattleUpdate, next: BattleUpdate): BattleUpdate {
  return {
    ...next,
    board: {
      kind: "delta",
      since: previous.update_seq,
      changes: changesBetween(boardOf(previous), boardOf(next)),
    },
  }
}

/** Nothing to play back, as in a baseline that answers a request. */
export const NO_EVENTS: BattleUpdate["events"] = { status: "available", batches: [], animate: [] }

/** Adds one seat's new events to its updates as one batch each, numbered in that seat's own order. */
export function eventNumbering(): (
  update: BattleUpdate,
  bodies: readonly EventBody[],
) => BattleUpdate {
  let batches = 0
  let events = 0
  return (update, bodies) => {
    if (bodies.length === 0) return update
    batches += 1
    const id = `b${String(batches)}`
    const numbered = bodies.map((body) => {
      events += 1
      const n = String(events)
      return { about: [], body, cause: `k${n}`, id: `e${n}`, parent: null, presentation_id: null }
    })
    return {
      ...update,
      events: { status: "available", batches: [{ id, events: numbered }], animate: [id] },
    }
  }
}
