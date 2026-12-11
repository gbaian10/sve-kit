import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, expect, it, vi } from "vitest"

import { boardOf } from "../../battle/board"
import type { Answer, HostMessage, Receipt } from "../../battle/contract"
import type { BattleBuild, InitMessage, SeatRequest } from "../../battle/engine/protocol"
import { ASKED_SCENES } from "../../battle/fixtures/asked"
import { ready, type TableSpec, update as tableUpdate } from "../../battle/fixtures/build"
import { SEP_FROM } from "../../battle/fixtures/decks"
import { SCENES } from "../../battle/fixtures/scenes"
import type { BattleSource } from "../../battle/source"
import * as data from "../../data"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { deltaTo, eventNumbering } from "../../test-utils/host-updates"
import { PracticeMatch } from "./PracticeMatch"

vi.mock("./battle-cards", async (importOriginal) => {
  const original = await importOriginal<typeof import("./battle-cards")>()
  return { ...original, useBattleCards: original.useCards }
})

/** Every source the battle screen was given, so a test can listen to it as another screen would. */
const screenSources = vi.hoisted(() => [] as BattleSource[])
vi.mock("./BattleScreen", async (importOriginal) => {
  const original = await importOriginal<typeof import("./BattleScreen")>()
  return {
    ...original,
    BattleScreen: (props: Parameters<typeof original.BattleScreen>[0]) => {
      screenSources.push(props.source)
      return <original.BattleScreen {...props} />
    },
  }
})

afterEach(() => {
  screenSources.length = 0
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  prefsStore.set(DEFAULT_PREFS)
})

async function practice(failure?: "manifest" | "printings" | "unsupported") {
  const scene = SCENES.find(({ id }) => id === "firstPlayer")
  if (!scene) throw new Error("missing first-player scene")
  const build: BattleBuild = {
    manifest: `sha256:${"1".repeat(64)}`,
    region: "jp",
    programs: { key: "programs", bytes: 1, path: "program.json", sha256: "unused" },
    leaders: { p1: scene.leaders[0], p2: scene.leaders[1] },
    options: {
      decks: [
        { construction: { kind: "class", value: "synthetic" }, main: ["p:test"], evolve: [] },
        { construction: { kind: "class", value: "synthetic" }, main: [], evolve: [] },
      ],
      control: ["player", "player"],
      max_submissions: 1,
      opponent: { seat: "p2", strategy: { kind: "basic" } },
    },
  }
  const printings = [build.leaders.p1.printing_id, build.leaders.p2.printing_id, "p:test"]
  const client: data.SnapshotClient = {
    base: "/cdn",
    status: () =>
      failure === "manifest"
        ? { state: "error", kind: "network", detail: "404" }
        : { state: "ready", dataVersion: "synthetic" },
    subscribe: () => () => undefined,
    load: () => Promise.resolve(),
    reload: () => Promise.resolve(),
    retry: () => Promise.resolve(),
    fragments: () => Promise.resolve([]),
    snapshot: () => ({
      dataVersion: "synthetic",
      manifestHash: build.manifest,
      printingReady: true,
      manifest: { errata_card_ids: {} },
      config: {},
      files: new Map(),
      bootstrap: [
        {
          file: "catalog",
          table: "card",
          value: {},
          identity: "card",
          rows: printings.map((id) => ({
            id,
            regions: [],
            engine_supported: id !== "p:test" || failure !== "unsupported",
          })),
        },
        {
          file: "catalog",
          table: "printing",
          value: { owner: { id: "set:test" } },
          identity: "printing",
          rows: printings.map((id) => ({ id, card_id: id, region: "jp", card_no: id })),
        },
      ],
    }),
    prefetchPrintings: () =>
      failure === "printings" ? Promise.reject(new Error("missing printing")) : Promise.resolve(),
  }
  vi.spyOn(data, "createSnapshotClient").mockReturnValue(client)

  let init: InitMessage | undefined
  const terminate = vi.fn()
  vi.stubGlobal(
    "Worker",
    class {
      postMessage(message: InitMessage) {
        init = message
      }
      terminate = terminate
    },
  )
  prefsStore.set({ uiLanguage: "zh-TW" })
  const view = await renderRoutes([{ path: "/", element: <PracticeMatch build={build} /> }])
  const start = screen.getByRole("button", { name: "開始練習對局" })
  expect(start).toBeDisabled()
  const playerPort = (messages: readonly HostMessage[] = scene.script.p1) => {
    expect(Object.keys(init?.ports ?? {})).toEqual(["p1"])
    const port = init?.ports.p1
    if (!port) throw new Error("missing player port")
    for (const message of messages) port.postMessage(message)
    return port
  }
  return { start, playerPort, started: () => init !== undefined, view, terminate }
}

it("waits for the pinned catalogue and a player's opening question, then submits through that seat", async () => {
  const user = userEvent.setup()
  const { start, playerPort, view, terminate, started } = await practice()
  await waitFor(() => {
    expect(started()).toBe(true)
  })
  const port = playerPort()
  try {
    const received = new Promise<SeatRequest>((resolve) => {
      port.onmessage = (event: MessageEvent<SeatRequest>) => {
        resolve(event.data)
      }
    })
    await waitFor(() => {
      expect(start).toBeEnabled()
    })
    await user.click(start)
    const group = await screen.findByRole("group", { name: "對局操作" })
    await user.click(within(group).getByRole("button", { name: "選擇先攻" }))
    expect(await received).toMatchObject({
      kind: "submit",
      submit: {
        command: { kind: "answer", question_id: "first-player", answer: { chosen: ["seat:p1"] } },
      },
    })
    view.unmount()
    expect(terminate).toHaveBeenCalledOnce()
  } finally {
    port.close()
  }
})

it.each(["manifest", "printings"] as const)(
  "blocks entry when the pinned %s cannot load",
  async (failure) => {
    const { start, started } = await practice(failure)
    expect(await screen.findByRole("alert")).toHaveTextContent("無法繼續")
    expect(start).toBeDisabled()
    expect(started()).toBe(false)
  },
)

it("refuses a deck with an unsupported card before preparing the match", async () => {
  const { start, started } = await practice("unsupported")
  expect(await screen.findByRole("alert")).toHaveTextContent("牌組含引擎尚未支援的卡")
  expect(start).toBeDisabled()
  expect(started()).toBe(false)
})

it("gives every listener of the practice source boards rebuilt from changes, late ones too", async () => {
  const { start, playerPort, started } = await practice()
  await waitFor(() => {
    expect(started()).toBe(true)
  })
  const scene = (id: string) => {
    const found = ASKED_SCENES.find((asked) => asked.id === id)
    if (found === undefined) throw new Error(`no ${id} scene`)
    return found
  }
  const mulligan = scene("mulligan")
  // The basic opponent takes the first turn itself and keeps its hand; then p1 is asked, and
  // redraws, and the opponent's first main phase begins.
  const goesFirst = (spec: TableSpec): TableSpec => ({
    ...spec,
    turn: { ...spec.turn, active: "p2", first_player: "p2" },
  })
  const waiting = {
    kind: "waiting",
    actor: "p2",
    context: { processing: null, dice: null },
  } as const
  const { table } = scene("firstPlayer")
  const [p1Seat, p2Seat] = table.seats.map((seat) => ({
    ...seat,
    hand: [],
    deck: seat.deck + seat.hand.length,
  }))
  if (p1Seat === undefined || p2Seat === undefined) throw new Error("two seats expected")
  const dealt = goesFirst(mulligan.table)
  const asking = tableUpdate(dealt, "p1", 2, mulligan.input ?? null)
  const question = asking.input.kind === "question" ? asking.input.question : undefined
  if (question?.shape.kind !== "mulligan") throw new Error("p1 is not asked to redraw")
  const redraw: Answer = {
    kind: "mulligan",
    redraw: true,
    bottom_order: question.shape.hand.map((candidate) => candidate.id),
  }
  const redrawn = mulligan.after([redraw])
  if (redrawn === null) throw new Error("the mulligan scene refuses a redraw")
  const [p1Redrawn, p2Opening] = redrawn.table.seats
  // Opening resources as the engine hands them out: the first seat 1 PP, the second 3 EP.
  const begun: TableSpec = {
    ...redrawn.table,
    turn: { active: "p2", first_player: "p2", phase: "main", elapsed_turns: [0, 1] },
    seats: [
      { ...p1Redrawn, ep: 3, epCapacity: 3, sep: 1, sepAvailableFrom: SEP_FROM.second },
      { ...p2Opening, pp: 1, maxPp: 1, sep: 1, sepAvailableFrom: SEP_FROM.first },
    ],
  }
  const told = eventNumbering()
  const whole = [
    tableUpdate({ ...table, seats: [p1Seat, p2Seat] }, "p1", 0, waiting),
    told(tableUpdate(dealt, "p1", 1, waiting), [{ kind: "game_started", first_player: "p2" }]),
    told(asking, [{ kind: "mulligan", player: "p2", redrawn: 0 }]),
    told(tableUpdate(begun, "p1", 3, waiting), [
      { kind: "mulligan", player: "p1", redrawn: 4 },
      { kind: "turn_started", turn: begun.turn },
    ]),
  ] as const
  const redrawing = deltaTo(whole[2], whole[3])
  // The redrawn cards go to the deck bottom unseen and leave the board: no change applies twice.
  expect(redrawing.board.kind === "delta" ? redrawing.board.changes.remove : []).toHaveLength(4)

  const port = playerPort([
    ready("p1"),
    whole[0],
    deltaTo(whole[0], whole[1]),
    deltaTo(whole[1], whole[2]),
  ])
  const requests: SeatRequest[] = []
  port.onmessage = (event: MessageEvent<SeatRequest>) => {
    requests.push(event.data)
  }
  try {
    await waitFor(() => {
      expect(start).toBeEnabled()
    })
    await userEvent.setup().click(start)
    await waitFor(() => {
      expect(screenSources).not.toHaveLength(0)
    })
    const source = screenSources.at(-1)
    if (source === undefined) throw new Error("the screen got no source")
    const first: HostMessage[] = []
    const second: HostMessage[] = []
    source.listen((message) => first.push(message))
    source.listen((message) => second.push(message))
    // The source opened on that question, so everything before it is already replayed.
    expect(first.map((message) => message.kind)).toEqual(["ready", "update", "update", "update"])

    const answered = source.submit({ kind: "answer", question_id: question.id, answer: redraw })
    await waitFor(() => {
      expect(requests).toHaveLength(1)
    })
    const [request] = requests
    if (request?.kind !== "submit") throw new Error("expected the redraw command")
    const applied: Receipt = {
      kind: "receipt",
      request_id: request.submit.request_id,
      result: "applied",
      rejection: null,
    }
    port.postMessage(applied)
    port.postMessage(redrawing)
    await expect(answered).resolves.toEqual(applied)
    await waitFor(() => {
      expect(first).toHaveLength(5)
    })
    const late: HostMessage[] = []
    source.listen((message) => late.push(message))

    const updates = first.filter((message) => message.kind === "update")
    expect(updates.map((message) => message.update_seq)).toEqual([0, 1, 2, 3])
    expect(updates.map(boardOf)).toEqual(whole.map(boardOf))
    // Each message reaches every listener once and as the same object, live or replayed.
    for (const other of [second, late]) {
      expect(other).toHaveLength(5)
      other.forEach((message, at) => {
        expect(message).toBe(first[at])
      })
    }
  } finally {
    port.close()
  }
})
