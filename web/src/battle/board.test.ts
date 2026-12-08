import { describe, expect, it } from "vitest"

import { boardOf, SeatBoard } from "./board"
import type { BattleUpdate, BoardChanges } from "./contract"
import { SCENES } from "./fixtures/scenes"

const first = SCENES[0].script.p1.find((message) => message.kind === "update")
if (first?.kind !== "update") throw new Error("the first scene shows a board")
const base = boardOf(first)
const [self, other] = base.players
const [kept, gone] = Object.keys(base.objects)
const keptView = kept === undefined ? undefined : base.objects[kept]
if (keptView === undefined || gone === undefined) throw new Error("two objects expected")

const at = (seq: number, board: BattleUpdate["board"]): BattleUpdate => ({
  ...first,
  update_seq: seq,
  board,
})
const delta = (since: number, changes: BoardChanges): BattleUpdate["board"] => ({
  kind: "delta",
  since,
  changes,
})
const none: BoardChanges = { upsert: {}, remove: [], replace: [] }
const changes: BoardChanges = {
  upsert: { "o-new": keptView },
  remove: [gone],
  replace: [
    { section: "player", value: { ...other, life: 3 } },
    { section: "turn", value: { ...base.turn, elapsed_turns: [9, 9] } },
  ],
}

const MISMATCH = "board changes do not apply to the board held"

/** `changes` applied to `base` through a seat board that holds it. */
const applied = (changes: BoardChanges) => {
  const board = new SeatBoard()
  board.resolve(at(1, { kind: "baseline", observation: base }))
  return boardOf(board.resolve(at(2, delta(1, changes))))
}

describe("applying changes", () => {
  it("replaces only what changed and leaves the held board untouched", () => {
    const before = structuredClone(base)
    const after = applied(changes)
    expect(base).toEqual(before)
    expect(Object.keys(after.objects).sort()).toEqual(
      [...Object.keys(base.objects).filter((handle) => handle !== gone), "o-new"].sort(),
    )
    expect(after.players).toEqual([self, { ...other, life: 3 }])
    expect(after.turn.elapsed_turns).toEqual([9, 9])
    expect(after.history).toBe(base.history)
    expect(after.players[0]).toBe(base.players[0])
  })

  it("refuses to remove a handle the board does not hold", () => {
    for (const absent of ["o-absent", "constructor"]) {
      expect(() => applied({ ...none, remove: [absent] })).toThrow(MISMATCH)
    }
  })
})

describe("SeatBoard", () => {
  it("follows its updates in order and drops the board on a gap", () => {
    const board = new SeatBoard()
    expect(() => board.resolve(at(2, delta(1, none)))).toThrow(MISMATCH)
    board.resolve(at(2, { kind: "baseline", observation: base }))
    const resolved = board.resolve(at(3, delta(2, changes)))
    expect(resolved.board.kind).toBe("baseline")
    expect(boardOf(resolved)).toEqual(applied(changes))
    expect(boardOf(board.resolve(at(5, delta(3, none))))).toEqual(boardOf(resolved))
    expect(() => board.resolve(at(7, delta(6, none)))).toThrow(MISMATCH)
    // A refused delta leaves nothing to build on, even one naming the last good update.
    expect(() => board.resolve(at(6, delta(5, none)))).toThrow(MISMATCH)
  })

  it("refuses another seat's changes", () => {
    const board = new SeatBoard()
    board.resolve(at(1, { kind: "baseline", observation: base }))
    expect(() => board.resolve({ ...at(2, delta(1, none)), viewer: "p2" })).toThrow(MISMATCH)
  })
})

it("reads only a whole board", () => {
  expect(() => boardOf(at(2, delta(1, none)))).toThrow(MISMATCH)
})
