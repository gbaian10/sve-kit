import "fake-indexeddb/auto"

import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  afterAll,
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  onTestFinished,
  vi,
} from "vitest"

import { buildSnapshot } from "../../../scripts/fixture/build"
import { type Card, CARDS } from "../../../scripts/fixture/cards"
import { routes } from "../../app/routes"
import { useRouteEdition, useSearchReadiness } from "../../app/snapshot"
import { createDeck } from "../../domain/deck/model"
import type { Deck, DeckBasis } from "../../domain/deck/types"
import type { UiLanguage } from "../../i18n"
import { decksStore, DEFAULT_PREFS, prefsStore } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { TestAppWorker } from "../../test-utils/app-workers"
import { serveFiles } from "../../test-utils/fixture-fetch"

beforeEach(() => vi.stubGlobal("Worker", TestAppWorker))

function titledPromo(code: string, intId: number, title: string): Card {
  const promo = CARDS.find((card) => card.id === "c:pr-001")
  const promoFace = promo?.faces[0]
  const promoPrinting = promo?.printings[0]
  if (!promo || !promoFace || !promoPrinting) throw new Error("Missing fixture promo")
  return {
    ...promo,
    id: `c:${code}`,
    faces: [{ ...promoFace, id: `f:${code}`, titles: [title] }],
    printings: [{ ...promoPrinting, id: `p:${code}`, cardNo: code.toUpperCase(), intId }],
  }
}

const titleCode = "umamusume_pretty_derby"
const built = await buildSnapshot({
  encodeImage: () => Promise.resolve(new TextEncoder().encode("stub")),
  cards: [
    ...CARDS.map((card): Card => {
      if (card.id === "c:bp01-020")
        return {
          ...card,
          ban: {
            region: "en",
            maxCopies: 0,
            effectiveFrom: "2026-04-01",
            announcedOn: "2026-03-15",
            state: "confirmed",
          },
        }
      if (card.id === "c:bp01-021" && card.ban)
        return { ...card, ban: { ...card.ban, effectiveUntil: "2026-04-03" } }
      return card
    }),
    titledPromo("pr-008", 3008, titleCode),
    titledPromo("pr-009", 3009, "granblue_fantasy"),
  ],
})

beforeAll(() => {
  serveFiles(built.files)
})
afterAll(() => {
  vi.unstubAllGlobals()
})
afterEach(async () => {
  prefsStore.set(DEFAULT_PREFS)
  await decksStore.reload()
  const state = decksStore.get()
  if (state.status === "ready") for (const deck of state.decks) await decksStore.remove(deck.id)
})

function SearchFixture() {
  const edition = useRouteEdition()
  const status = useSearchReadiness(edition)
  return status.phase === "ready" && status.edition === edition ? (
    <span data-testid="search-ready" />
  ) : null
}

async function prepareSearch(initialEntry: string) {
  const { container, unmount } = await renderRoutes(
    [{ path: "/decks/:deckId", Component: SearchFixture }],
    { initialEntries: [initialEntry] },
  )
  try {
    await within(container).findByTestId("search-ready")
  } finally {
    unmount()
  }
}

async function openBuilder({
  basis = { kind: "class", classCode: "royal" },
  edition = "jp",
  uiLanguage = "zh-TW",
  main = [],
}: {
  readonly basis?: DeckBasis
  readonly edition?: Deck["edition"]
  readonly uiLanguage?: UiLanguage
  readonly main?: Deck["main"]
} = {}) {
  const deck = createDeck(
    { name: "王族測試", edition, basis },
    new Date("2026-11-03T00:00:00.000Z"),
  )
  await decksStore.save({ ...deck, main })
  prefsStore.set({ uiLanguage, viewMode: "grid" })
  const initialEntry = `/decks/${deck.id}${edition === "en" ? "?ed=en" : ""}`
  // The cold search index and the builder render compete on jsdom's thread.
  await prepareSearch(initialEntry)
  const { router } = await renderRoutes(routes, { initialEntries: [initialEntry] })
  return { ...deck, router }
}

function findPoolCard(name: RegExp) {
  // A missing card is normal while the worker loads. Only print the DOM if the wait fails.
  return waitFor(() => {
    const card = screen.queryByRole("link", { name })
    if (!card) throw new Error(`Card pool did not show a link matching ${name.toString()}`)
    return card
  })
}

function setAprilDay(day: number) {
  vi.setSystemTime(new Date(2026, 3, day, 12))
}

function setTestClock(date: Date) {
  vi.useFakeTimers({ toFake: ["Date"] })
  vi.setSystemTime(date)
  onTestFinished(() => {
    vi.useRealTimers()
  })
}

function stored(id: string): Deck | undefined {
  const state = decksStore.get()
  return state.status === "ready" ? state.decks.find((deck) => deck.id === id) : undefined
}

/** A window whose width the test changes: the 1180px query matches once `wide` is set. */
function resizableWindow() {
  const listeners = new Set<() => void>()
  let wide = false
  const media = vi.spyOn(window, "matchMedia").mockImplementation(
    (query: string) =>
      ({
        matches: wide && query.includes("1180px"),
        media: query,
        onchange: null,
        addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
        removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener),
        dispatchEvent: () => false,
      }) as unknown as MediaQueryList,
  )
  onTestFinished(() => {
    media.mockRestore()
  })
  return (next: boolean) => {
    wide = next
    for (const listener of listeners) listener()
  }
}

describe("DeckBuilderPage", () => {
  it("blocks a fourth copy, saves it to the maybeboard and checks the move back", async () => {
    const deck = await openBuilder()
    const user = userEvent.setup()
    // The steppers appear once the pool's results and the deck's card facts have both loaded.
    await screen.findAllByRole("button", { name: "加一張 試作の見習い兵" }, { timeout: 25_000 })
    const pool = () => document.querySelector<HTMLElement>("[data-card-pool]") ?? document.body
    const add = () => within(pool()).getByRole("button", { name: "加一張 試作の見習い兵" })
    await waitFor(() => {
      expect(add()).toBeEnabled()
    })
    await user.click(add())
    // The rule's limit stays the denominator however many copies are in.
    expect(add().parentElement).toHaveTextContent("1/3")
    await user.click(add())
    await user.click(add())
    expect(add()).toBeDisabled()
    expect(add()).toHaveAccessibleDescription("主牌組同名卡最多 3 張。")
    await user.click(within(pool()).getByRole("button", { name: "加入備牌：試作の見習い兵" }))
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-001", count: 3 }])
    expect(stored(deck.id)?.side).toEqual([{ cardId: "c:bp01-001", count: 1 }])
    // Below 1180 px the deck is a sheet over the pool.
    await user.click(screen.getByRole("button", { name: "打開牌組" }))
    const list = await screen.findByRole("region", { name: "主牌組" })
    expect(within(list).getByRole("button", { name: "試作の見習い兵" })).toBeInTheDocument()
    const move = () =>
      within(screen.getByRole("region", { name: "備牌" })).getByRole("button", {
        name: "移回牌組：試作の見習い兵",
      })
    expect(move()).toBeDisabled()
    expect(screen.getByText("此牌組目前不能開打")).toBeVisible()
    expect(screen.getByText(/主牌組卡牌數量不足（3 張/u)).toBeVisible()
    await user.click(within(list).getByRole("button", { name: "減一張 試作の見習い兵" }))
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-001", count: 2 }])
    expect(move()).toBeEnabled()
    await user.click(move())
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-001", count: 3 }])
    expect(stored(deck.id)?.side).toEqual([])
    await user.click(screen.getByRole("button", { name: "繼續加卡" }))
    expect(screen.queryByRole("dialog", { name: "牌組" })).not.toBeInTheDocument()
  }, 60_000)

  it("updates the JP pool and its warning when a one-copy rule begins and ends", async () => {
    setTestClock(new Date(2026, 2, 31, 12))
    const deck = await openBuilder({ basis: { kind: "class", classCode: "witch" } })
    const user = userEvent.setup()
    const mage = await findPoolCard(/BP01-021/u)
    const fireball = await findPoolCard(/BP01-020/u)
    const add = () => screen.getByRole("button", { name: "加一張 試作の魔導士" })
    await waitFor(() => {
      expect(add()).toBeEnabled()
    })
    await user.click(add())
    expect(add().parentElement).toHaveTextContent("1/3")
    expect(within(mage).queryByText("限1")).not.toBeInTheDocument()
    expect(within(fireball).queryByText("禁止")).not.toBeInTheDocument()

    act(() => {
      setAprilDay(1)
      window.dispatchEvent(new Event("focus"))
    })
    expect(await within(mage).findByText("限1")).toBeVisible()
    expect(add().parentElement).toHaveTextContent("1/1")
    await user.click(add())
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-021", count: 2 }])
    await user.click(screen.getByRole("button", { name: "打開牌組" }))
    expect(
      await screen.findByRole("button", {
        name: /目前有 2 張.*殿堂入り.*2026-04-01.*不可在標準環境使用/u,
      }),
    ).toHaveTextContent("禁限")
    act(() => {
      prefsStore.set({ uiLanguage: "ja" })
    })
    expect(
      await screen.findByText(/殿堂入り.*2026-04-01.*スタンダードで使用できません/u),
    ).toBeVisible()
    expect(screen.getByText("総合ルール 6.1.1.2")).toBeVisible()

    act(() => {
      setAprilDay(3)
      window.dispatchEvent(new Event("focus"))
    })
    expect(screen.queryByText(/殿堂入り.*スタンダードで使用できません/u)).not.toBeInTheDocument()
    await user.click(screen.getByRole("button", { name: "カードを追加する" }))
    expect(within(mage).queryByText("1枚制限")).not.toBeInTheDocument()
    expect(
      screen.getByRole("button", { name: "試作の魔導士 を 1 枚追加" }).parentElement,
    ).toHaveTextContent("2/3")
  })

  it("uses the English edition's own restrictions and lets the builder add a banned card", async () => {
    setTestClock(new Date(2026, 3, 1, 12))
    const deck = await openBuilder({
      basis: { kind: "class", classCode: "witch" },
      edition: "en",
      uiLanguage: "en",
    })
    const user = userEvent.setup()
    const fireball = await findPoolCard(/BP01EN-020/u)
    expect(await within(fireball).findByText("Banned")).toBeVisible()
    expect(within(await findPoolCard(/BP01EN-021/u)).queryByText("Limit 1")).not.toBeInTheDocument()
    const add = screen.getByRole("button", { name: "Add one Prototype Fireball" })
    await user.click(add)
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-020", count: 1 }])
    expect(add.parentElement).toHaveTextContent("1/0")
    expect(add).toBeEnabled()
    await user.click(screen.getByRole("button", { name: "Open the deck" }))
    expect(
      await screen.findByRole("button", {
        name: /Prototype Fireball.*banned in Standard from 2026-04-01/u,
      }),
    ).toHaveTextContent("Restriction")
    expect(screen.getByText("CR 6.1.1.2")).toBeVisible()
  })

  it("offers the deck action in the card dialog opened from a single result", async () => {
    const decode = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "decode")
    Object.defineProperty(HTMLImageElement.prototype, "decode", {
      configurable: true,
      value: () => Promise.resolve(),
    })
    onTestFinished(() => {
      if (decode) Object.defineProperty(HTMLImageElement.prototype, "decode", decode)
      else Reflect.deleteProperty(HTMLImageElement.prototype, "decode")
    })
    const deck = await openBuilder({ main: [{ cardId: "c:bp01-001", count: 3 }] })
    const user = userEvent.setup()
    const search = await screen.findByRole("combobox", { name: "搜尋卡片" })
    await user.type(search, "BP01-001")
    await screen.findByText("共 1 張")
    await user.click(await screen.findByRole("link", { name: /BP01-001/u }))
    const dialog = await screen.findByRole("dialog", { name: "單卡面板" })
    const add = await within(dialog).findByRole("button", { name: "加一張 試作の見習い兵" })
    expect(add.parentElement).toHaveTextContent("3/3")
    expect(add).toBeDisabled()
    await user.click(within(dialog).getByRole("button", { name: "加入備牌：試作の見習い兵" }))
    expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-001", count: 3 }])
    expect(stored(deck.id)?.side).toEqual([{ cardId: "c:bp01-001", count: 1 }])
  })

  it("marks the restriction filter as incomplete beyond coverage even with no active entries", async () => {
    setTestClock(new Date(2026, 9, 1, 12))
    await openBuilder({ basis: { kind: "class", classCode: "witch" } })
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: "打開牌組" }))
    expect(await screen.findByText("卡表快照對判定日的禁限資料覆蓋不完整。")).toBeVisible()
    expect(await screen.findByText(/一覽觀測日 2026-09-29/u)).toBeVisible()
    await user.click(screen.getByRole("button", { name: "繼續加卡" }))
    await user.click(screen.getByRole("button", { name: /^篩選/u }))
    expect(await screen.findByText(/只列已知限制；來源尚有缺口/u)).toBeInTheDocument()
  })

  it("filters a shared promo pack by the selected title on each card", async () => {
    await openBuilder({ basis: { kind: "title", titleCode } })
    const matching = await findPoolCard(/PR-008/u)
    expect(matching).toBeVisible()
    expect(screen.queryByRole("link", { name: /PR-00[19]/u })).not.toBeInTheDocument()

    await userEvent.setup().click(screen.getByRole("switch", { name: "只看可放進這副牌組的卡" }))
    expect(await findPoolCard(/PR-009/u)).toBeVisible()
    expect(await findPoolCard(/PR-001/u)).toBeVisible()
  })

  it("keeps unsupported cards buildable and reports them alongside construction checks", async () => {
    const deck = await openBuilder({ basis: { kind: "class", classCode: "elf" } })
    const user = userEvent.setup()
    const card = await findPoolCard(/BP01-010/u)
    expect(card).toHaveTextContent("引擎尚未支援")
    await user.click(await screen.findByRole("button", { name: "加一張 試作の妖精" }))
    await waitFor(() => {
      expect(stored(deck.id)?.main).toEqual([{ cardId: "c:bp01-010", count: 1 }])
    })
    await user.click(screen.getByRole("button", { name: "打開牌組" }))
    expect(await screen.findByRole("button", { name: "含引擎尚未支援的卡" })).toBeVisible()
    expect(await screen.findByText(/主牌組卡牌數量不足（1 張/u)).toBeVisible()
  })

  it("sets the leader from the pool and keeps other classes out by default", async () => {
    const deck = await openBuilder()
    const user = userEvent.setup()
    await user.click(
      await screen.findByRole("button", { name: "把 試作の王 設為主戰者" }, { timeout: 25_000 }),
    )
    await waitFor(() => {
      expect(stored(deck.id)?.leader).toEqual({ cardId: "c:sd01-001" })
    })
    // The pool shows the royal deck's cards and neutral ones only.
    expect(screen.queryByRole("button", { name: "加一張 試作の妖精" })).not.toBeInTheDocument()
  }, 60_000)

  it("says so when the deck does not exist", async () => {
    prefsStore.set({ uiLanguage: "zh-TW" })
    await renderRoutes(routes, { initialEntries: ["/decks/missing"] })
    expect(await screen.findByText("找不到這副牌組")).toBeInTheDocument()
  })

  it("offers leaders of every class to a neutral deck", async () => {
    await openBuilder({ basis: { kind: "class", classCode: "neutral" } })
    const user = userEvent.setup()
    await user.click(await screen.findByRole("radio", { name: "主戰者" }, { timeout: 25_000 }))
    expect(
      await screen.findByRole("button", { name: "把 試作の王 設為主戰者" }, { timeout: 25_000 }),
    ).toBeInTheDocument()
  }, 60_000)

  it("keeps the pool one cell per card: its filters offer no result unit", async () => {
    await openBuilder()
    const user = userEvent.setup()
    await screen.findAllByRole("button", { name: "加一張 試作の見習い兵" }, { timeout: 25_000 })
    await user.click(screen.getByRole("button", { name: /^篩選/u }))
    expect(await screen.findByRole("combobox", { name: "代表版次" })).toBeInTheDocument()
    expect(screen.queryByRole("combobox", { name: "顯示方式" })).not.toBeInTheDocument()
  }, 60_000)

  it("puts the deck behind a summary bar below 1180 px; back closes the deck sheet", async () => {
    const { router, id } = await openBuilder()
    const user = userEvent.setup()
    const open = await screen.findByRole("button", { name: "打開牌組" }, { timeout: 25_000 })
    expect(open).toHaveTextContent("王族測試")
    await user.click(open)
    expect(await screen.findByRole("dialog", { name: "牌組" })).toBeInTheDocument()
    await act(async () => {
      await router.navigate(-1)
    })
    expect(screen.queryByRole("dialog", { name: "牌組" })).not.toBeInTheDocument()
    expect(router.state.location.pathname).toBe(`/decks/${id}`)
  }, 60_000)

  it("closes the sheet and the dialog opened in it, with their back entries, on widening to three columns", async () => {
    const setWide = resizableWindow()
    const { router, id } = await openBuilder()
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: "打開牌組" }, { timeout: 25_000 }))
    const sheet = await screen.findByRole("dialog", { name: "牌組" })
    await user.click(await within(sheet).findByRole("button", { name: "匯出／分享" }))
    expect(await screen.findByRole("dialog", { name: "匯出／分享" })).toBeInTheDocument()

    await act(async () => {
      setWide(true)
      await Promise.resolve()
    })
    await waitFor(() => {
      expect(router.state.location.state).toBeNull()
    })
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByRole("complementary", { name: "牌組" })).toBeInTheDocument()
    expect(router.state.location.pathname).toBe(`/decks/${id}`)

    await act(async () => {
      setWide(false)
      await Promise.resolve()
    })
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
  }, 60_000)

  it("also drops a card opened from the sheet when the layout widens", async () => {
    const setWide = resizableWindow()
    const deck = createDeck(
      { name: "單卡", edition: "jp", basis: { kind: "class", classCode: "royal" } },
      new Date("2026-11-03T00:00:00.000Z"),
    )
    await decksStore.save({ ...deck, main: [{ cardId: "c:bp01-001", count: 1 }] })
    prefsStore.set({ uiLanguage: "zh-TW", viewMode: "grid" })
    const { router } = await renderRoutes(routes, { initialEntries: [`/decks/${deck.id}`] })
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: "打開牌組" }, { timeout: 25_000 }))
    const list = await screen.findByRole("region", { name: "主牌組" }, { timeout: 25_000 })
    await user.click(
      await within(list).findByRole("button", { name: "試作の見習い兵" }, { timeout: 25_000 }),
    )
    await waitFor(() => {
      expect(router.state.location.search).toContain("card=")
    })

    await act(async () => {
      setWide(true)
      await Promise.resolve()
    })
    await waitFor(() => {
      expect(router.state.location.state).toBeNull()
    })
    expect(router.state.location.pathname + router.state.location.search).toBe(`/decks/${deck.id}`)
  }, 60_000)
})
