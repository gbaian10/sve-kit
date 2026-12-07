import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, expect, it, vi } from "vitest"

import type { BattleBuild, InitMessage, SeatRequest } from "../../battle/engine/protocol"
import { SCENES } from "../../battle/fixtures/scenes"
import * as data from "../../data"
import { DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { PracticeMatch } from "./PracticeMatch"

vi.mock("./battle-cards", async (importOriginal) => {
  const original = await importOriginal<typeof import("./battle-cards")>()
  return { ...original, useBattleCards: original.useCards }
})

afterEach(() => {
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
  const playerPort = () => {
    expect(Object.keys(init?.ports ?? {})).toEqual(["p1"])
    const port = init?.ports.p1
    if (!port) throw new Error("missing player port")
    for (const message of scene.script.p1) port.postMessage(message)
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
