// @vitest-environment node
import { readFileSync } from "node:fs"
import path from "node:path"

import { afterEach, describe, expect, it, vi } from "vitest"

import { boardOf } from "../board"
import type { Notice } from "../contract"
import {
  type BattleWorker,
  ChannelClosedError,
  type ChannelPort,
  ChannelStoppedError,
  CommandOutstandingError,
  HotSeat,
  type OpponentShown,
  OpponentWatch,
  SeatChannel,
  startLocalBattle,
} from "./client"
import type {
  BattleUpdate,
  InitMessage,
  MatchOptions,
  Receipt,
  Seat,
  SeatMessage,
  SeatRequest,
} from "./protocol"

const opened: MessagePort[] = []
afterEach(() => {
  for (const port of opened.splice(0)) port.close()
})

/** A channel plus the Worker end of its port. */
function pair(seat: Seat = "p1") {
  const { port1, port2 } = new MessageChannel()
  opened.push(port1, port2)
  const requests: SeatRequest[] = []
  port2.onmessage = (event: MessageEvent<SeatRequest>) => {
    requests.push(event.data)
  }
  return { channel: new SeatChannel(seat, port1), worker: port2, requests }
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 10))

const receipt = (id: string): Receipt => ({
  kind: "receipt",
  request_id: id,
  result: "applied",
  rejection: null,
})

/** The contract's baseline example: a question for its viewer. */
const asked = JSON.parse(
  readFileSync(
    path.resolve(
      import.meta.dirname,
      "../../../../sim/battle-contract/fixtures/host/update-baseline.json",
    ),
    "utf8",
  ),
) as BattleUpdate

const update = (seat: Seat, seq: number): BattleUpdate => ({
  ...asked,
  viewer: seat,
  update_seq: seq,
})

const concede = { kind: "concede" } as const

describe("SeatChannel", () => {
  it("allows one command in flight and pairs its receipt by request id", async () => {
    const { channel, worker, requests } = pair()
    const first = channel.submit(concede)
    await expect(channel.submit(concede)).rejects.toBeInstanceOf(CommandOutstandingError)
    await tick()
    expect(requests).toEqual([
      { kind: "submit", submit: { kind: "submit", request_id: "p1-c1", command: concede } },
    ])
    expect(channel.busy).toBe(true)
    worker.postMessage(receipt("someone-else"))
    worker.postMessage(receipt("p1-c1"))
    await expect(first).resolves.toEqual(receipt("p1-c1"))
    expect(channel.busy).toBe(false)
    void channel.submit(concede)
    await tick()
    expect(requests.at(-1)).toEqual({
      kind: "submit",
      submit: { kind: "submit", request_id: "p1-c2", command: concede },
    })
  })

  it("passes other messages to listeners in order and fails the command on a host error", async () => {
    const { channel, worker } = pair()
    const seen: SeatMessage[] = []
    channel.listen((message) => seen.push(message))
    const pending = channel.submit(concede)
    worker.postMessage(update("p1", 1))
    worker.postMessage({ kind: "host_error", format: 2, reason: "budget" })
    await expect(pending).rejects.toBeInstanceOf(ChannelStoppedError)
    expect(seen.map((message) => message.kind)).toEqual(["update", "host_error"])
  })

  it("rebuilds each board from the changes sent and stops on changes that do not follow it", async () => {
    const { channel, worker, requests } = pair()
    const seen: SeatMessage[] = []
    channel.listen((message) => seen.push(message))
    const turn = { ...boardOf(asked).turn, elapsed_turns: [3, 2] as [number, number] }
    const changed = (seq: number, since: number): BattleUpdate => ({
      ...update("p1", seq),
      board: {
        kind: "delta",
        since,
        changes: { upsert: {}, remove: [], replace: [{ section: "turn", value: turn }] },
      },
    })
    worker.postMessage(update("p1", 1))
    worker.postMessage(changed(2, 1))
    await tick()
    const [, rebuilt] = seen
    if (rebuilt?.kind !== "update") throw new Error("the change was not delivered")
    expect(boardOf(rebuilt)).toEqual({ ...boardOf(asked), turn })
    const pending = channel.submit(concede)
    worker.postMessage(changed(4, 3))
    await expect(pending).rejects.toBeInstanceOf(ChannelStoppedError)
    expect(seen.slice(2)).toEqual([{ kind: "host_error", format: 2, reason: "projection" }])
    expect(channel.baseline()).toBeUndefined()
    await expect(channel.submit(concede)).rejects.toBeInstanceOf(ChannelStoppedError)
    await tick()
    expect(requests).toHaveLength(1)
  })

  it("ignores everything after close and refuses new commands", async () => {
    const { channel, worker, requests } = pair()
    const seen: SeatMessage[] = []
    channel.listen((message) => seen.push(message))
    const pending = channel.submit(concede)
    channel.close()
    await expect(pending).rejects.toBeInstanceOf(ChannelClosedError)
    worker.postMessage(update("p1", 9))
    worker.postMessage(receipt("p1-c1"))
    channel.baseline()
    await tick()
    expect(seen).toEqual([])
    await expect(channel.submit(concede)).rejects.toBeInstanceOf(ChannelClosedError)
    // Only the command sent before close reached the Worker; nothing after it.
    expect(requests).toEqual([
      { kind: "submit", submit: { kind: "submit", request_id: "p1-c1", command: concede } },
    ])
  })
})

describe("HotSeat", () => {
  function hotSeat(viewer: Seat = "p1") {
    const p1 = pair("p1")
    const p2 = pair("p2")
    const shown: [Seat, number | undefined][] = []
    let notices: readonly Notice[] = []
    const hot = new HotSeat({ p1: p1.channel, p2: p2.channel }, viewer, (seat, latest, pending) => {
      shown.push([seat, latest?.update_seq])
      notices = pending
    })
    return { hot, p1, p2, shown, notices: () => notices }
  }

  /** Reply to a baseline request the way the Worker does: marker first, then the update. */
  function reply(worker: MessagePort, request: SeatRequest | undefined, latest: BattleUpdate) {
    if (request?.kind !== "baseline") throw new Error("expected a baseline request")
    worker.postMessage({ kind: "baseline_start", request_id: request.request_id })
    worker.postMessage(latest)
  }

  it("shows only the viewer and reloads that seat after a switch", async () => {
    const { hot, p1, p2, shown, notices } = hotSeat()
    const look = (owner: Seat): Notice => ({
      id: "n1",
      kind: "look",
      source: null,
      cards: [{ card: { printing_id: `secret-${owner}`, face: 0 }, owner, position: 0 }],
    })
    p1.worker.postMessage({ ...update("p1", 1), notices: [look("p1")] })
    p2.worker.postMessage({ ...update("p2", 1), notices: [look("p2")] })
    await tick()
    expect(shown).toEqual([["p1", 1]])
    expect(notices()).toEqual([look("p1")])

    hot.switchTo("p2")
    expect(hot.latest).toBeUndefined()
    expect(notices()).toEqual([])
    p1.worker.postMessage(update("p1", 2))
    await tick()
    expect(p2.requests).toEqual([{ kind: "baseline", request_id: "p2-b1" }])
    reply(p2.worker, p2.requests[0], update("p2", 1))
    p2.worker.postMessage(update("p2", 2))
    await tick()
    expect(hot.viewer).toBe("p2")
    expect(notices()).toEqual([look("p2")])
    expect(shown).toEqual([
      ["p1", 1],
      ["p2", undefined],
      ["p2", 1],
      ["p2", 2],
    ])

    void hot.submit(concede)
    hot.setAutoAnswer(true)
    await tick()
    expect(p2.requests.slice(1)).toMatchObject([
      { kind: "submit" },
      { kind: "auto_answer", enabled: true },
    ])
    expect(p1.requests).toEqual([])

    hot.dismissNotice("n1")
    p2.worker.postMessage({ ...update("p2", 3), notices: [look("p2")] })
    await tick()
    expect(notices()).toEqual([])
    hot.switchTo("p1")
    await tick()
    reply(p1.worker, p1.requests[0], update("p1", 2))
    await tick()
    expect(notices()).toEqual([look("p1")])
  })

  it("does not take an older queued baseline as the reply to this switch", async () => {
    const { hot, p2, shown } = hotSeat()
    // The start baseline and a later update for p2 are still on the port when the user switches.
    p2.worker.postMessage(update("p2", 1))
    p2.worker.postMessage(update("p2", 2))
    hot.switchTo("p2")
    await tick()
    expect(hot.latest).toBeUndefined()
    expect(shown).toEqual([["p2", undefined]])
    reply(p2.worker, p2.requests[0], update("p2", 2))
    await tick()
    expect(hot.latest).toEqual(update("p2", 2))
  })

  it("ignores replies to earlier switches after switching back and forth", async () => {
    const { hot, p1, p2 } = hotSeat()
    hot.switchTo("p2")
    hot.switchTo("p1")
    hot.switchTo("p2")
    await tick()
    expect(p2.requests).toEqual([
      { kind: "baseline", request_id: "p2-b1" },
      { kind: "baseline", request_id: "p2-b2" },
    ])
    expect(p1.requests).toEqual([{ kind: "baseline", request_id: "p1-b1" }])
    reply(p2.worker, p2.requests[0], update("p2", 1))
    p2.worker.postMessage(update("p2", 2))
    await tick()
    expect(hot.latest).toBeUndefined()
    reply(p2.worker, p2.requests[1], update("p2", 2))
    await tick()
    expect(hot.latest).toEqual(update("p2", 2))
  })

  for (const stop of [
    { kind: "host_error", format: 2, reason: "projection" },
    { kind: "load_error", code: "engine" },
  ] as const) {
    for (const inFlight of [false, true]) {
      it(`stops for good on ${stop.kind} (command in flight: ${String(inFlight)})`, async () => {
        const { hot, p1, p2, shown } = hotSeat()
        p1.worker.postMessage(update("p1", 1))
        await tick()
        expect(hot.latest?.input.kind).toBe("question")
        // Settle into a value right away so the rejection is observed before the assertion.
        const pending = inFlight
          ? hot.submit(concede).then(
              () => "receipt",
              (error: unknown) => error,
            )
          : undefined
        await tick()
        const sent = p1.requests.length
        // The Worker broadcasts the stop to every seat.
        p1.worker.postMessage(stop)
        p2.worker.postMessage(stop)
        await tick()
        if (pending !== undefined) expect(await pending).toBeInstanceOf(ChannelStoppedError)
        expect(hot.stopped).toEqual(stop)
        expect(hot.latest).toBeUndefined()
        expect(shown.at(-1)).toEqual(["p1", undefined])
        await expect(hot.submit(concede)).rejects.toBeInstanceOf(ChannelStoppedError)
        await expect(p1.channel.submit(concede)).rejects.toBeInstanceOf(ChannelStoppedError)
        expect(p1.channel.baseline()).toBeUndefined()
        hot.switchTo("p2")
        // A late update cannot revive interaction.
        p1.worker.postMessage(update("p1", 2))
        p2.worker.postMessage(update("p2", 2))
        await tick()
        expect(hot.latest).toBeUndefined()
        expect(p1.requests).toHaveLength(sent)
        expect(p2.requests).toEqual([])
        expect(p1.channel.stopped).toEqual(stop)
        expect(p1.channel.busy).toBe(false)
      })
    }
  }

  for (const submitter of ["p1", "p2"] as const) {
    for (const first of ["p1", "p2"] as const) {
      it(`keeps the ${submitter} load detail on its seat when ${first} stops first`, async () => {
        const legal = submitter === "p1" ? "p2" : "p1"
        const { hot, p1, p2, shown } = hotSeat(legal)
        const ports = { p1, p2 }
        const unavailable = { kind: "load_error", code: "match" } as const
        const privateStop = { kind: "load_error", code: "deck_printing" } as const
        const stopFor = (seat: Seat) => (seat === submitter ? privateStop : unavailable)
        ports[legal].worker.postMessage(update(legal, 1))
        await tick()
        ports[first].worker.postMessage(stopFor(first))
        await tick()
        expect(hot.latest).toBeUndefined()
        expect(shown.at(-1)).toEqual([legal, undefined])
        expect(hot.stopped).toEqual(unavailable)
        await expect(hot.submit(concede)).rejects.toMatchObject({ stop: unavailable })
        hot.setAutoAnswer(true)

        hot.switchTo(submitter)
        const received = first === submitter ? privateStop : unavailable
        expect(hot.stopped).toEqual(received)
        await expect(hot.submit(concede)).rejects.toMatchObject({ stop: received })
        const second = first === "p1" ? "p2" : "p1"
        ports[second].worker.postMessage(stopFor(second))
        await tick()
        expect(hot.stopped).toEqual(privateStop)
        await expect(hot.submit(concede)).rejects.toMatchObject({ stop: privateStop })

        hot.switchTo(legal)
        ports[legal].worker.postMessage(update(legal, 2))
        await tick()
        expect(hot.latest).toBeUndefined()
        expect(hot.stopped).toEqual(unavailable)
        await expect(hot.submit(concede)).rejects.toMatchObject({ stop: unavailable })
        expect(p1.requests).toEqual([])
        expect(p2.requests).toEqual([])
      })
    }
  }

  it("keeps a shared host fault when the viewing channel is still waiting", async () => {
    const p1 = pair("p1")
    const p2 = pair("p2")
    const shown: unknown[] = []
    const hot = new HotSeat({ p1: p1.channel, p2: p2.channel }, "p1", () => {
      shown.push(hot.stopped)
    })
    const stopped = { kind: "host_error", format: 2, reason: "budget" } as const
    p2.worker.postMessage(stopped)
    await tick()
    expect(shown).toEqual([stopped])
    await expect(hot.submit(concede)).rejects.toMatchObject({ stop: stopped })
    expect(p1.requests).toEqual([])
  })
})

describe("startLocalBattle", () => {
  it("transfers one port per player seat and tears everything down on terminate", async () => {
    let init: InitMessage | undefined
    let transferred: Transferable[] = []
    let terminated = false
    const worker: BattleWorker = {
      postMessage(message, transfer) {
        init = message
        transferred = transfer
      },
      terminate() {
        terminated = true
      },
    }
    const options: MatchOptions = {
      decks: [
        { construction: { kind: "class", value: "c" }, main: [], evolve: [] },
        { construction: { kind: "class", value: "c" }, main: [], evolve: [] },
      ],
      control: ["policy", "player"],
      max_submissions: 1,
    }
    const battle = startLocalBattle(options, () => worker)
    expect(Object.keys(battle.channels)).toEqual(["p2"])
    expect(Object.keys(init?.ports ?? {})).toEqual(["p2"])
    expect(transferred).toHaveLength(1)
    const port = init?.ports.p2
    if (port === undefined) throw new Error("p2 port missing")
    opened.push(port)
    const seen: SeatMessage[] = []
    battle.channels.p2?.listen((message) => seen.push(message))
    battle.terminate()
    expect(terminated).toBe(true)
    port.postMessage(update("p2", 1))
    await tick()
    expect(seen).toEqual([])
  })

  it("holds no channel for the opponent and clears the player's watch on terminate", async () => {
    let init: InitMessage | undefined
    const worker: BattleWorker = {
      postMessage(message) {
        init = message
      },
      terminate: () => undefined,
    }
    const deck = { construction: { kind: "class" as const, value: "c" }, main: [], evolve: [] }
    const battle = startLocalBattle(
      {
        decks: [deck, deck],
        control: ["player", "player"],
        max_submissions: 1,
        opponent: { seat: "p1", strategy: { kind: "basic" } },
      },
      () => worker,
    )
    expect(Object.keys(battle.channels)).toEqual(["p2"])
    expect(Object.keys(init?.ports ?? {})).toEqual(["p2"])
    const port = init?.ports.p2
    const channel = battle.channels.p2
    if (port === undefined || channel === undefined) throw new Error("p2 channel missing")
    opened.push(port)
    const shown: OpponentShown[] = []
    vi.useFakeTimers()
    try {
      const watch = new OpponentWatch(channel, (now) => shown.push(now))
      await new Promise<void>((resolve) => {
        const unsubscribe = channel.listen(() => {
          unsubscribe()
          resolve()
        })
        port.postMessage({ kind: "opponent", state: "thinking", think: 1 })
      })
      vi.advanceTimersByTime(300)
      expect(shown).toEqual(["thinking"])
      battle.terminate()
      vi.advanceTimersByTime(10_000)
      expect(shown).toEqual(["thinking", "none"])
      watch.close()
    } finally {
      vi.useRealTimers()
    }
  })
})

describe("OpponentWatch", () => {
  /** A watch on a channel whose Worker end the test speaks for, synchronously. */
  function watched() {
    const port: ChannelPort = {
      onmessage: null,
      postMessage: () => undefined,
      close: () => undefined,
    }
    const channel = new SeatChannel("p1", port)
    const shown: OpponentShown[] = []
    const watch = new OpponentWatch(channel, (now) => shown.push(now))
    const say = (message: SeatMessage) => {
      port.onmessage?.({ data: message } as MessageEvent<SeatMessage>)
    }
    return { watch, shown, say }
  }
  const thinking = (think: number) => ({ kind: "opponent", state: "thinking", think }) as const
  const idle = (think: number) => ({ kind: "opponent", state: "idle", think }) as const

  afterEach(() => {
    vi.useRealTimers()
  })

  it("hints after a delay, offers to end a stalled think, and lets only its own idle end it", () => {
    vi.useFakeTimers()
    const { watch, shown, say } = watched()
    say(thinking(1))
    vi.advanceTimersByTime(299)
    expect(shown).toEqual([])
    // The next think replaces the first before the hint is due; the first one's idle comes later.
    say(thinking(2))
    say(idle(1))
    vi.advanceTimersByTime(300)
    expect(shown).toEqual(["thinking"])
    vi.advanceTimersByTime(9_699)
    expect(shown).toEqual(["thinking"])
    vi.advanceTimersByTime(1)
    expect(shown).toEqual(["thinking", "stalled"])
    say(idle(1))
    expect(shown).toEqual(["thinking", "stalled"])
    say(idle(2))
    expect(shown).toEqual(["thinking", "stalled", "none"])
    // A quick think shows nothing at all.
    say(thinking(3))
    say(idle(3))
    vi.advanceTimersByTime(10_000)
    expect(shown).toEqual(["thinking", "stalled", "none"])
    watch.close()
  })

  it("clears on the end of the match, on a stop and on close", () => {
    vi.useFakeTimers()
    const finished = {
      ...update("p1", 2),
      input: { kind: "finished", winner: "p2", reason: "concession" },
    }
    for (const end of [
      finished as BattleUpdate,
      { ...update("p1", 2), input: { kind: "engine_fault", can_concede: false } } as BattleUpdate,
      { kind: "host_error", format: 2, reason: "budget" } as const,
      { kind: "load_error", code: "engine" } as const,
      undefined,
    ]) {
      const { watch, shown, say } = watched()
      say(thinking(1))
      vi.advanceTimersByTime(300)
      expect(shown).toEqual(["thinking"])
      if (end === undefined) watch.close()
      else say(end)
      expect(shown).toEqual(["thinking", "none"])
      // No timer of the ended think fires later.
      vi.advanceTimersByTime(10_000)
      expect(shown).toEqual(["thinking", "none"])
      watch.close()
    }
  })
})
