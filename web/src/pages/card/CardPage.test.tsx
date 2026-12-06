import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useRef } from "react"
import { useParams } from "react-router"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { useListEntryState } from "../../app/listEntryState"
import { useCardSnapshot } from "../../app/snapshot"
import { ToastProvider } from "../../components/ui/Toast"
import { stringValue } from "../../data"
import { CardRouteError } from "../../domain/cardRoute"
import { DEFAULT_PREFS, prefsStore, showsOtherEdition } from "../../settings"
import { renderRoutes } from "../../test-utils"
import { useCardOverlay } from "../cards/CardOverlay"
import { type CardFrame, CardView } from "./CardPage"

function CardPage({ frame }: { readonly frame?: CardFrame } = {}) {
  const { catalog, client, status } = useCardSnapshot()
  const params = useParams()
  const cardNo = frame?.key ?? params["cardNo"]
  const intId = params["intId"]
  const row = cardNo
    ? (catalog?.index.printingByCardNo("jp", cardNo) ??
      catalog?.index.printingByCardNo("en", cardNo))
    : catalog?.index
        .printingsOf("c:synthetic")
        .find((row) => typeof row["int_id"] === "number" && String(row["int_id"]) === intId)
  return (
    <CardView
      client={client}
      {...(frame ? { frame } : {})}
      status={status}
      catalog={catalog}
      pending={state.navigating}
      resolved={
        row
          ? {
              id: stringValue(row["id"]),
              cardId: "c:synthetic",
              cardOwner: "BP-SYNTHETIC",
              printingOwner: "BP-SYNTHETIC",
              region: row["region"] === "en" ? "en" : "jp",
              cardNo: cardNo ?? "BP-SYNTHETIC",
              cardNoState: "official",
            }
          : undefined
      }
    />
  )
}

vi.mock("../cards/CardOverlayContent", () => ({
  CardOverlayContent: ({ frame }: { readonly frame: CardFrame }) => <CardPage frame={frame} />,
}))

function CardPanel({ deckAction }: { readonly deckAction?: CardFrame["deckAction"] } = {}) {
  const [entry] = useListEntryState()
  const overlay = useCardOverlay({
    entry,
    background: "?q=synthetic",
    pages: 1,
    unit: "printing",
    cells: [],
    listScroll: useRef({ top: 0, left: 0 }),
    root: useRef<HTMLElement>(null),
    onReturned: () => undefined,
    presentation: "panel",
    ...(deckAction ? { deckAction } : {}),
  })
  return (
    <ToastProvider>
      {overlay.drawer}
      {overlay.modal}
    </ToastProvider>
  )
}

// The page shows a toast after copying its link, so it needs the shell's provider around it.
const card = {
  element: (
    <ToastProvider>
      <CardPage />
    </ToastProvider>
  ),
}

const paragraphs = (root: Element, lang: string) =>
  [...root.querySelectorAll(`p[lang="${lang}"]`)].map((p) => p.textContent)

const state = vi.hoisted(() => ({
  evolve: false,
  traits: ["synthetic"],
  available: false,
  current: false,
  crossRegion: false,
  comparisonReady: false,
  comparisonPhase: "idle",
  comparisonStart: false,
  navigating: false,
  linkFailure: false,
  linkReads: 0,
  printingsFailure: false,
  doubleFace: false,
  order: null as { key: string; printingId: string; cardNo?: string }[] | null,
  suggestions: [] as { cardId: string; printingId: string; cardNo: string }[],
  multiplePrintings: false,
  printingRows: null as
    | {
        id: string
        card_id: string
        home_set_id?: string
        region: string
        card_no: string
        card_no_state?: "none"
        catalog_state?: "unlisted"
        int_id?: number
        printed_code?: string
        manual_name_unit_id?: string
        manual_available_on?: string
        manual_date_precision?: "day" | "month"
        rarity_code?: string
        rarity_raw?: string
        premium: boolean
      }[]
    | null,
  manualNameUnits: new Map<string, { lang: "ja" | "en"; text: string }>(),
  translated: false,
  reportable: false,
  reportVersion: "preview-20261121T010000Z-0001",
  originalName: false,
  sections: false,
  // A recognisable image per printing face, so identity checks can read it back from the DOM.
  images: false,
  summary: false,
  engineSupported: true,
  candidates: [] as { printing_id: string; revision_id: string | null }[],
  classification: "same_effect",
  /** Revision ids whose effect has no translation in any language. */
  untranslated: [] as string[],
  /** Revision ids whose printed effect is blank on the official page. */
  blank: [] as string[],
  /** The face's `printed_text_state` in the print-detail band; the face itself has no text. */
  printedTextState: null as string | null,
  /** What the artist read gives back: credited, nobody credited, or a failed read. */
  credits: null as "found" | "none" | "failed" | null,
  basisPrintingId: "p:undated",
  undated: [{ id: "p:undated", cardNo: "PR-SYNTHETIC" }],
  /** A printing the official database does not list: no number, no card text, a manual name. */
  unlisted: null as {
    printedCode: string | null
    references: string[]
    date?: string | null
    precision?: "day" | "month" | "unknown"
  } | null,
  /** A collab printing: its own printed name, counted as the card's name. */
  treatedAs: false,
  wording: vi.fn(),
}))
vi.mock("../../data", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../data")>()),
  artCredits: () =>
    state.credits === "failed"
      ? Promise.reject(new Error("synthetic read failure"))
      : Promise.resolve(
          new Map(
            state.credits === "found"
              ? [["a:synthetic", [{ id: "y:synthetic", name: "合成繪師" }]]]
              : [],
          ),
        ),
  otherOfficialCardLink: () => {
    state.linkReads += 1
    return state.linkFailure
      ? Promise.reject(new Error("synthetic link failure"))
      : Promise.resolve(undefined)
  },
  // The synthetic snapshot cannot build a real catalog; the printings read returns the page's own.
  cardPrintings: async () => {
    const catalog = (await import("../../app/snapshot")).useCardSnapshot().catalog
    if (!state.printingsFailure || !catalog) return catalog
    return {
      ...catalog,
      index: {
        ...catalog.index,
        printingsOf: () => {
          throw new Error("synthetic printing overlay identity mismatch")
        },
      },
    }
  },
}))
vi.mock("../../app/printing-detail", () => ({
  loadPrintedTextState: () => Promise.resolve(state.printedTextState ?? undefined),
}))

vi.mock("../../app/other-edition", () => ({
  useOtherEdition: (_client: unknown, _edition: unknown, _enabled: unknown, ready: boolean) => {
    state.comparisonStart = ready
    const source = useCardSnapshot().catalog
    return {
      phase: showsOtherEdition(prefsStore.get(), state.crossRegion ? "en" : "jp")
        ? state.comparisonPhase
        : "idle",
      catalog:
        state.comparisonReady &&
        showsOtherEdition(prefsStore.get(), state.crossRegion ? "en" : "jp")
          ? {
              ...source,
              index: {
                ...source?.index,
                printingsOf: (id: string) =>
                  source?.index
                    .printingsOf(id)
                    .filter((row) => row["region"] !== (state.crossRegion ? "en" : "jp")) ?? [],
              },
            }
          : undefined,
      retry: () => undefined,
    }
  },
}))
vi.mock("../../app/snapshot", () => {
  const snapshot = { manifestHash: "synthetic", manifest: { data_as_of: "2026-10-24" } }
  const reportSnapshot = { ...snapshot, dataVersion: state.reportVersion }
  const printing = () => ({
    id: "p:synthetic",
    card_no: "BP-SYNTHETIC",
    home_set_id: "BP-SYNTHETIC",
    card_id: "c:synthetic",
    region: state.crossRegion ? "en" : "jp",
    int_id: 42,
    faces: [{ face_id: "f:synthetic", art_id: "a:synthetic" }],
    ...(state.unlisted
      ? {
          card_no: "",
          card_no_state: "none",
          catalog_state: "unlisted",
          printed_code: state.unlisted.printedCode,
          manual_name_unit_id: "t:manual",
          manual_type_code: "ep",
          manual_available_on: state.unlisted.date ?? null,
          manual_date_precision: state.unlisted.precision ?? "unknown",
          reference_urls: state.unlisted.references,
        }
      : {}),
  })
  // Most cases leave the exact name pending to exercise the catalog stand-in.
  const annotatedText = (
    _client: unknown,
    owner: { kind: string; id: string },
    field: string,
    _language: string,
    _edition: string,
    _resolver: unknown,
    ordinal: number | null,
  ) => ({
    readiness: {
      basic: field === "effect" || field === "section" || state.originalName ? "ready" : "pending",
      source: "none",
      annotations: "none",
    },
    value:
      field === "name" && state.originalName && owner.id === "rev:other"
        ? {
            original: { unit: { text: "Synthetic original name", lang: "ja" }, annotation: null },
            concepts: [],
            explanations: [],
            cards: [],
            keywords: [],
            abilities: [],
          }
        : owner.kind === "face_revision" && (field === "effect" || field === "section")
          ? {
              ...(state.sections && field === "effect"
                ? {
                    originalSections: [
                      {
                        ordinal: 1,
                        label: `Synthetic ${owner.id === "rev:other" ? "older" : "selected"} heading`,
                      },
                      { ordinal: 3 },
                    ],
                  }
                : {}),
              original: {
                unit: {
                  text: state.blank.includes(owner.id)
                    ? ""
                    : field === "section"
                      ? `Synthetic ${owner.id === "rev:other" ? "older" : "selected"} reminder ${String(ordinal)}`
                      : owner.id === "rev:other"
                        ? "Synthetic older effect"
                        : "Synthetic selected effect",
                  lang: "ja",
                },
                annotation: null,
              },
              ...(state.translated &&
              _language === "zh-Hant" &&
              !state.untranslated.includes(owner.id) &&
              !state.blank.includes(owner.id)
                ? {
                    translated: {
                      unit: {
                        text:
                          field === "section"
                            ? `合成${owner.id === "rev:other" ? "舊版" : "新版"}補充譯文 ${String(ordinal)}`
                            : owner.id === "rev:other"
                              ? "合成舊版譯文"
                              : "合成新版譯文",
                        lang: "zh-Hant",
                      },
                      annotation: null,
                    },
                  }
                : {}),
              concepts: [],
              explanations: [],
              cards: [],
            }
          : null,
  })
  return {
    useImageIndex: () =>
      state.images
        ? {
            cardImage: (printingId: string, faceId: string) => ({
              src: `/synthetic/${printingId}/${faceId}.webp`,
              width: 63,
              height: 88,
            }),
            asset: () => undefined,
            known: () => true,
          }
        : undefined,
    useAnnotatedText: annotatedText,
    useAnnotatedTexts: (
      client: unknown,
      pointers: readonly {
        owner: { kind: string; id: string }
        field: string
        ordinal: number | null
      }[],
      language: string,
      edition: string,
      resolver: unknown,
    ) =>
      pointers.map((pointer) =>
        annotatedText(
          client,
          pointer.owner,
          pointer.field,
          language,
          edition,
          resolver,
          pointer.ordinal,
        ),
      ),
    afterPaint: (task: () => void) => {
      const timer = setTimeout(task, 0)
      return () => {
        clearTimeout(timer)
      }
    },
    useSearchReadiness: () => ({
      phase: "ready",
      generation: 1,
      updating: false,
      retry: () => undefined,
    }),
    useRouteEdition: () => "jp",
    useWorkerSuggestions: (text: string, edition: string) => ({
      lastInput: { state: { text }, edition },
      result: {
        phase: "complete",
        suggestions: text === "" ? [] : state.suggestions.map((summary) => ({ summary })),
      },
      images: undefined,
    }),
    useNeighbours: (_query: unknown, target: string | null, maxItems?: number) => {
      const all =
        state.order ??
        (state.doubleFace
          ? [
              { key: "c:synthetic", printingId: "p:synthetic" },
              { key: "c:other", printingId: "p:synthetic" },
            ]
          : [])
      // Like the index: the loaded order when the target names one of its cells, else nothing.
      const loaded = all.slice(0, maxItems)
      const order = loaded.some((item) => item.key === target || item.printingId === target)
        ? loaded
        : []
      return {
        result: {
          phase: "complete",
          page: {
            items: order.map((item) => ({
              ...item,
              summary: {
                cardNo: "cardNo" in item ? item.cardNo : "BP-SYNTHETIC",
                printingId: item.printingId,
              },
            })),
          },
        },
      }
    },
    useCardSnapshot: () => ({
      status: { state: "ready" },
      client: {
        snapshot: () => (state.reportable ? reportSnapshot : state.credits ? snapshot : null),
        cardLocation: () => Promise.resolve(undefined),
      },
      catalog: {
        // Previous/next walk this order; the synthetic card is first, so only "next" is enabled.
        results: () =>
          state.order ??
          (state.doubleFace
            ? [
                { key: "c:synthetic", printingId: "p:synthetic" },
                { key: "c:other", printingId: "p:synthetic" },
              ]
            : []),
        summary: () =>
          state.unlisted
            ? {
                cardId: "c:synthetic",
                printingId: "p:synthetic",
                faceId: "f:synthetic",
                cardNo: "",
                cardNoState: "none",
                intId: 42,
                unlisted: true,
                printedCode: state.unlisted.printedCode,
                region: "jp",
                classCode: null,
                name: { original: { lang: "ja", text: "ガルミーユ×うどん" }, translations: {} },
                cost: null,
                attack: null,
                defense: null,
              }
            : state.doubleFace || state.summary
              ? {
                  cardId: "c:synthetic",
                  printingId: "p:synthetic",
                  faceId: "f:synthetic",
                  cardNo: "BP-SYNTHETIC",
                  region: "jp",
                  classCode: null,
                  rarityCode: "sr",
                  premium: true,
                  // A pending card's catalog name is the card-number stand-in.
                  name: {
                    original: {
                      lang: "ja",
                      text: state.originalName ? "BP-SYNTHETIC" : "Synthetic front",
                    },
                    translations: {},
                  },
                  cost: 1,
                  attack: 1,
                  defense: 1,
                  ...(state.treatedAs
                    ? {
                        name: {
                          original: { lang: "ja", text: "ラプラスの魔 ラプラス・ダークネス" },
                          translations: { "zh-Hant": "合成拉普拉斯譯名" },
                        },
                        treatedAs: {
                          original: { lang: "ja", text: "吸血姫・ヴァンピィ" },
                          translations: { "zh-Hant": "合成吸血姫譯名" },
                        },
                      }
                    : {}),
                }
              : undefined,
        index: {
          cards: [{ id: "c:synthetic" }],
          card: () => ({
            id: "c:synthetic",
            home_set_id: "BP-SYNTHETIC",
            engine_supported: state.engineSupported,
          }),
          family: () => ({ id: "BP-SYNTHETIC", code: "bp-synthetic", public_code: "BP-SYN" }),
          printingsOf: () =>
            state.printingRows ??
            (state.multiplePrintings
              ? [
                  { ...printing(), card_no: "BP-SYNTHETIC" },
                  { ...printing(), id: "p:second", card_no: "BP-SECOND" },
                  { ...printing(), id: "p:third", card_no: "BP-THIRD" },
                ]
              : [printing()]),
          printingByCardNo: (region: string, cardNo: string) => {
            if (state.crossRegion && region === "jp") return undefined
            const matching = state.order?.find((item) => item.cardNo === cardNo)
            return matching
              ? { ...printing(), id: matching.printingId, card_no: cardNo }
              : printing()
          },
          facesOf: () => [{ id: "f:synthetic" }, ...(state.doubleFace ? [{ id: "f:back" }] : [])],
          wording: (face: string, region: string) => {
            state.wording(face, region)
            // An unlisted face has no observation, so it has no wording state either.
            if (state.unlisted) return undefined
            return {
              classification: state.classification,
              basis_printing_id: state.basisPrintingId,
              display: {
                revision_id: state.available ? "rev:synthetic" : null,
                basis: state.current
                  ? "current"
                  : state.available
                    ? "latest_known_release"
                    : "candidates",
              },
              candidates: state.candidates,
              undated_printing_ids: state.undated.map((printing) => printing.id),
            }
          },
          displayRevision: (face: string) =>
            state.originalName || state.unlisted
              ? undefined
              : state.doubleFace
                ? {
                    id: face === "f:back" ? "rev:back" : "rev:front",
                    name_unit_id: face === "f:back" ? "t:back" : "t:front",
                    cost: 2,
                    translations:
                      face === "f:back"
                        ? [
                            {
                              field: "name",
                              target_lang: "zh-Hant",
                              translation_id: "tr:back",
                              basis: "jp_source",
                            },
                          ]
                        : [],
                  }
                : state.available
                  ? { id: "rev:synthetic", face_id: "f:synthetic", name_unit_id: "t:synthetic" }
                  : undefined,
          revision: (id: string) => ({
            id,
            name_unit_id: "t:synthetic",
            translations: [],
            class_code: "royal",
            type_code: "follower",
            traits: state.traits,
            special_kinds: state.evolve ? ["evolve"] : [],
            cost: 3,
            attack: 4,
            defense: 5,
          }),
          translation: () => ({ text_unit_id: "t:back-translated", low_confidence: true }),
          vocabulary: (kind: string, code: string) =>
            kind === "rarity" && code === "lg"
              ? { label_unit_id: "t:rarity", translations: [] }
              : undefined,
          textUnit: (id: string) =>
            state.manualNameUnits.get(id) ?? {
              lang: "ja",
              text:
                id === "t:rarity"
                  ? "傳說"
                  : id === "t:back"
                    ? "Synthetic back"
                    : id === "t:back-translated"
                      ? "合成背面譯名"
                      : "Synthetic presentation name",
            },
          printing: (id: string) => {
            const undated = state.undated.find((printing) => printing.id === id)
            return {
              ...printing(),
              id,
              home_set_id: "BP-SYNTHETIC",
              card_no: state.unlisted
                ? ""
                : (undated?.cardNo ?? (id === "p:synthetic" ? "BP-SYNTHETIC" : "BP-OTHER")),
            }
          },
        },
      },
    }),
  }
})

beforeEach(() => {
  state.evolve = false
  state.credits = null
  state.traits = ["synthetic"]
  state.originalName = false
  state.available = false
  state.multiplePrintings = false
  state.printingRows = null
  state.manualNameUnits.clear()
  state.translated = false
  state.reportable = false
  state.sections = false
  state.images = false
  state.summary = false
  state.engineSupported = true
  state.candidates = [
    { printing_id: "p:synthetic", revision_id: "rev:other" },
    { printing_id: "p:undated", revision_id: "rev:synthetic" },
  ]
  state.current = false
  state.crossRegion = false
  state.comparisonReady = false
  state.comparisonPhase = "idle"
  state.comparisonStart = false
  state.navigating = false
  state.linkFailure = false
  state.linkReads = 0
  state.printingsFailure = false
  state.doubleFace = false
  state.order = null
  state.suggestions = []
  state.undated = [{ id: "p:undated", cardNo: "PR-SYNTHETIC" }]
  state.unlisted = null
  state.treatedAs = false
  state.classification = "same_effect"
  state.untranslated = []
  state.blank = []
  state.printedTextState = null
  state.basisPrintingId = "p:undated"
  state.wording.mockClear()
})

afterEach(() => {
  prefsStore.set(DEFAULT_PREFS)
})

it("reports the current card from the side panel and returns to it on close or Back", async () => {
  state.available = true
  state.current = true
  state.translated = true
  state.reportable = true
  state.candidates = [
    { printing_id: "p:synthetic", revision_id: "rev:synthetic" },
    { printing_id: "p:second", revision_id: "rev:synthetic" },
  ]
  state.undated = []
  state.order = [
    { key: "p:synthetic", printingId: "p:synthetic", cardNo: "BP-SYNTHETIC" },
    { key: "p:second", printingId: "p:second", cardNo: "BP-SECOND" },
  ]
  const user = userEvent.setup()
  const { router } = await renderRoutes([{ path: "/cards", element: <CardPanel /> }], {
    initialEntries: ["/cards?q=synthetic", "/cards?q=synthetic&card=BP-SYNTHETIC"],
  })
  const panel = screen.getByRole("complementary")
  const report = "回報這張卡的問題"
  const dialog = () => screen.getByRole("dialog", { name: report })
  const initialKey = router.state.location.key

  await user.click(within(panel).getByRole("button", { name: report }))
  expect(within(dialog()).getByText("BP-SYNTHETIC")).toBeVisible()
  await user.click(within(dialog()).getByRole("button", { name: "關閉" }))
  expect(screen.queryByRole("dialog", { name: report })).toBeNull()
  expect(router.state.location.key).toBe(initialKey)

  await user.click(within(panel).getByRole("button", { name: "下一張" }))
  const nextKey = router.state.location.key
  await user.click(within(panel).getByRole("button", { name: "回報譯文問題" }))
  expect(within(dialog()).getByText("BP-SECOND")).toBeVisible()
  expect(within(dialog()).getByText("JP")).toBeVisible()
  expect(within(dialog()).getByText(state.reportVersion)).toBeVisible()
  expect(within(dialog()).getByRole("combobox", { name: "問題類型" })).toHaveValue("translation")

  await act(() => router.navigate(-1))
  expect(screen.queryByRole("dialog", { name: report })).toBeNull()
  expect(router.state.location.key).toBe(nextKey)
  expect(panel).toBeVisible()
})

it("keeps the previous card's controls in place without operating on it during a switch", async () => {
  state.reportable = true
  state.order = [
    { key: "p:synthetic", printingId: "p:synthetic", cardNo: "BP-SYNTHETIC" },
    { key: "p:second", printingId: "p:second", cardNo: "BP-SECOND" },
  ]
  const path = "/cards?q=synthetic&card=BP-SYNTHETIC"
  const { router } = await renderRoutes(
    [{ path: "/cards", element: <CardPanel deckAction={() => <button>Add to deck</button>} /> }],
    { initialEntries: [path] },
  )
  const next = screen.getByRole("button", { name: "下一張" })
  const report = screen.getByRole("button", { name: "回報這張卡的問題" })
  const deckAction = screen.getByRole("button", { name: "Add to deck" })
  expect(next).toBeEnabled()
  expect(report).toBeEnabled()

  state.navigating = true
  await act(() => router.navigate(path))
  expect(next).toBeVisible()
  expect(next).toBeDisabled()
  expect(report).toBeVisible()
  expect(report).toBeDisabled()
  expect(deckAction.closest("[inert]")).toBeInTheDocument()
  await userEvent.keyboard("{ArrowRight}")
  expect(router.state.location.search).toBe("?q=synthetic&card=BP-SYNTHETIC")
})

describe("original card titles", () => {
  it("shows the unsupported-engine notice above the card name", async () => {
    state.engineSupported = false
    state.originalName = true
    state.summary = true
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
      language: "en",
    })
    const notice = screen.getByText(
      "The battle engine doesn't support this card's effect yet. Decks with this card can't enter lobby battles.",
    )
    const name = screen.getByRole("heading", { level: 2, name: "Synthetic original name" })
    expect(notice).toBeVisible()
    expect(notice.compareDocumentPosition(name) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it.each(["zh-TW", "ja", "en"] as const)(
    "shows the original name when no translation or display revision exists in %s",
    async (language) => {
      state.originalName = true
      state.doubleFace = true
      await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
        language,
      })
      expect(
        screen.getAllByRole("heading", { level: 2, name: "Synthetic original name" })[0],
      ).toHaveAttribute("lang", "ja")
      expect(
        screen.queryByRole("heading", { level: 2, name: "BP-SYNTHETIC" }),
      ).not.toBeInTheDocument()
    },
  )
})

describe("the artist line", () => {
  const open = () => {
    state.summary = true
    state.originalName = true
    return renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
      language: "zh-TW",
    })
  }

  it("says so, as plain text, when the official page credits nobody", async () => {
    state.credits = "none"
    await open()
    const line = await screen.findByText("官方未標示", { exact: false })
    expect(line.closest("[data-card-artists]")).toHaveTextContent("繪師：官方未標示")
    expect(line.closest("[data-card-artists]")?.querySelector("a")).toBeNull()
  })

  it("leaves the line out when the read failed instead of claiming nobody is credited", async () => {
    state.credits = "failed"
    await open()
    await screen.findByRole("heading", { level: 2 })
    await waitFor(() => {
      expect(document.querySelector("[data-card-artists]")).toBeNull()
    })
    expect(screen.queryByText("官方未標示")).not.toBeInTheDocument()
  })
})

describe("plain wording on the card page", () => {
  it.each(["errata", "pending_review"] as const)(
    "says the newer wording applies when the wording is classified %s",
    async (classification) => {
      state.available = true
      state.current = true
      state.translated = true
      state.classification = classification
      await renderRoutes([{ path: "/cards/:cardNo", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
      })
      expect(screen.getByText("合成舊版譯文")).toBeVisible()
      expect(screen.getByText("Synthetic older effect")).toBeVisible()
      expect(document.querySelector("[data-wording-note]")).toHaveTextContent(
        "與 PR-SYNTHETIC 文字描述略有差異，以較新的寫法為準。",
      )
      expect(screen.queryByText(/意思相同/)).not.toBeInTheDocument()
    },
  )
  it("borrows the latest wording's translation when this printing's revision has none", async () => {
    state.available = true
    state.current = true
    state.translated = true
    state.untranslated = ["rev:other"]
    await renderRoutes([{ path: "/cards/:cardNo", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    const region = screen.getByRole("region", { name: "效果" })
    const translation = region
    const original = region.querySelector<HTMLElement>("[data-original]")
    if (!original) throw new Error("original box expected")
    expect(paragraphs(translation, "zh-Hant")).toEqual(["合成新版譯文"])
    expect(within(translation).getByText("機器譯文 · 非官方")).toBeVisible()
    expect(
      within(translation).getByText("此版次的卡文尚無譯文，顯示的是最新寫法的譯文。"),
    ).toBeVisible()
    expect(paragraphs(original, "ja")).toEqual(["Synthetic older effect"])
    expect(screen.queryByText("Synthetic selected effect")).not.toBeInTheDocument()
    expect(document.querySelector("[data-wording-note]")).toHaveTextContent("PR-SYNTHETIC")
  })
  it("names one printing per other wording when the face has three", async () => {
    state.available = true
    state.current = true
    state.translated = true
    state.candidates = [
      { printing_id: "p:synthetic", revision_id: "rev:other" },
      { printing_id: "p:second", revision_id: "rev:synthetic" },
      { printing_id: "p:third", revision_id: "rev:third" },
      { printing_id: "p:fourth", revision_id: "rev:third" },
    ]
    state.undated = [
      { id: "p:second", cardNo: "BP-SECOND" },
      { id: "p:third", cardNo: "BP-THIRD" },
      { id: "p:fourth", cardNo: "BP-FOURTH" },
    ]
    state.basisPrintingId = "p:second"
    state.multiplePrintings = true
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    const note = document.querySelector("[data-wording-note]")
    expect(note).toHaveTextContent("與 BP-SECOND、BP-FOURTH 文字描述略有差異，但意思相同。")
    expect(note).not.toHaveTextContent("BP-THIRD")
  })
  it("shows the latest wording alone when this printing's official text is blank", async () => {
    state.available = true
    state.current = true
    state.translated = true
    state.blank = ["rev:other"]
    state.printedTextState = "unknown"
    await renderRoutes([{ path: "/cards/:cardNo", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    expect(screen.getByText("合成新版譯文")).toBeVisible()
    expect(screen.getByText("Synthetic selected effect")).toBeVisible()
    expect(screen.getAllByText("原文")[0]).toBeVisible()
    // The state comes from the print-detail band, not from a printed text unit (there is none).
    expect(await screen.findByText("印刷文字尚未確認")).toBeVisible()
    expect(screen.queryByText("這張卡沒有效果文字")).not.toBeInTheDocument()
    expect(document.querySelector("[data-wording-note]")).toBeNull()
  })
  it.each(["ja", "en"] as const)(
    "keeps sections in the original language without Traditional Chinese in %s",
    async (language) => {
      state.available = true
      state.translated = true
      state.sections = true
      state.undated = []
      await renderRoutes([{ path: "/cards/:cardNo", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
        language,
      })
      const effect = document.querySelector('[data-field="effect"]')
      if (!effect) throw new Error("effect region missing")
      expect(document.querySelectorAll('[data-field="effect"]')).toHaveLength(1)
      // No translation is expected in this language: only this printing's own text shows.
      expect(paragraphs(effect, "ja")).toEqual([
        "Synthetic older effect",
        "Synthetic older reminder 1",
        "Synthetic older reminder 3",
      ])
      expect(document.querySelectorAll('p[lang="zh-Hant"]')).toHaveLength(0)
      expect(screen.queryByText("Synthetic selected effect")).not.toBeInTheDocument()
      expect(document.querySelector("[data-wording-note]")).toHaveTextContent("BP-OTHER")
    },
  )
  it("switches between candidates' own effect and sections without changing the printing", async () => {
    state.available = true
    state.translated = true
    state.sections = true
    state.images = true
    state.summary = true
    state.candidates.push({ printing_id: "p:synthetic", revision_id: "rev:synthetic" })
    const { router, i18n } = await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    const identity = () => {
      const slot = document.querySelector("[data-image-printing]")
      const image = slot?.querySelector("img")
      return {
        printing: slot?.getAttribute("data-image-printing"),
        face: slot?.getAttribute("data-image-face"),
        src: image?.getAttribute("src"),
        zoom: screen.getByRole("button", { name: /Synthetic front/ }).getAttribute("aria-label"),
      }
    }
    const before = identity()
    const pathname = router.state.location.pathname
    expect(pathname).toMatch(/^\/cards\/BP-SYNTHETIC/)
    expect(before).toEqual({
      printing: "p:synthetic",
      face: "f:synthetic",
      src: "/synthetic/p:synthetic/f:synthetic.webp",
      zoom: "放大卡圖：Synthetic front",
    })
    const [older, selected] = [...document.querySelectorAll("details")]
    if (!older || !selected) throw new Error("two candidates expected")
    expect(selected).toHaveAttribute("open")
    expect(older).not.toHaveAttribute("open")
    expect(paragraphs(selected, "ja")).toEqual([
      "Synthetic selected effect",
      "Synthetic selected reminder 1",
      "Synthetic selected reminder 3",
    ])
    expect(within(selected).getByText("Synthetic selected heading")).toBeVisible()
    expect(within(selected).getByText("目前顯示的卡文")).toBeVisible()
    expect(paragraphs(older, "ja")).toEqual([])
    await userEvent.click(within(older).getByText("BP-SYNTHETIC"))
    expect(older).toHaveAttribute("open")
    expect(paragraphs(older, "ja")).toEqual([
      "Synthetic older effect",
      "Synthetic older reminder 1",
      "Synthetic older reminder 3",
    ])
    expect(within(older).getByText("Synthetic older heading")).toBeVisible()
    expect(document.querySelectorAll('p[lang="zh-Hant"]')).toHaveLength(0)
    expect(router.state.location.pathname).toBe(pathname)
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("BP-SYNTHETIC")
    expect(identity()).toEqual(before)
    // Text preference and UI language only change what is shown for the same printing.
    act(() => {
      prefsStore.set({ effectLanguage: "translated" })
    })
    expect(identity()).toEqual(before)
    expect(paragraphs(older, "ja")).toHaveLength(3)
    await act(() => i18n.changeLanguage("en"))
    expect(identity()).toEqual({ ...before, zoom: "Enlarge card image: Synthetic front" })
    expect(paragraphs(older, "ja")).toEqual([
      "Synthetic older effect",
      "Synthetic older reminder 1",
      "Synthetic older reminder 3",
    ])
    expect(document.querySelectorAll('p[lang="zh-Hant"]')).toHaveLength(0)
    expect(state.wording).toHaveBeenCalledWith("f:synthetic", "jp")
    expect(state.wording).not.toHaveBeenCalledWith("f:synthetic", "en")
  })
  it.each(["zh-TW", "ja", "en"] as const)(
    "shows this printing's own original in %s",
    async (language) => {
      state.available = true
      state.current = true
      state.candidates.push({ printing_id: "p:additional", revision_id: "rev:other" })
      const { container } = await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
        language,
      })
      expect(screen.getByText("Synthetic older effect")).toBeVisible()
      expect(screen.queryByText("Synthetic selected effect")).not.toBeInTheDocument()
      expect(document.querySelector("[data-wording-note]")).not.toBeNull()
      expect(container.querySelectorAll("details")).toHaveLength(0)
    },
  )
  it("does not claim an unknown candidate has no effect", async () => {
    state.candidates = [{ printing_id: "p:synthetic", revision_id: null }]
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    expect(screen.getByText("這些版次的卡文還在確認中")).toBeVisible()
    expect(screen.queryByText("這張卡沒有效果文字")).not.toBeInTheDocument()
  })
  it.each(["/cards/BP-SYNTHETIC", "/p/42"])(
    "uses the resolved printing's region for %s",
    async (path) => {
      state.crossRegion = true
      state.available = true
      await renderRoutes(
        [
          { path: "/cards/:cardNo/:slug?", ...card },
          { path: "/p/:intId/:slug?", ...card },
        ],
        { initialEntries: [path] },
      )
      expect(state.wording).toHaveBeenCalledWith("f:synthetic", "en")
      expect(screen.getByText("Synthetic older effect")).toBeVisible()
    },
  )
})

describe("collab printing names", () => {
  it.each([
    ["original", "ラプラスの魔 ラプラス・ダークネス", "視為「吸血姫・ヴァンピィ」"],
    ["translated", "合成拉普拉斯譯名", "視為「合成吸血姫譯名」"],
    ["both", "ラプラスの魔 ラプラス・ダークネス", "視為「吸血姫・ヴァンピィ」（合成吸血姫譯名）"],
  ] as const)(
    "titles the printing by its own name and names the card it counts as (%s)",
    async (nameDisplay, title, treatedAs) => {
      state.summary = true
      state.treatedAs = true
      prefsStore.set({ uiLanguage: "zh-TW", nameDisplay })
      await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
      })
      expect(
        await screen.findByRole("heading", { level: 2, name: new RegExp(title) }),
      ).toBeVisible()
      expect(screen.getByText(treatedAs)).toBeVisible()
      // Both: the printed name's translation is shown beside its original, as for any name.
      if (nameDisplay === "both") expect(screen.getByText("合成拉普拉斯譯名")).toBeVisible()
    },
  )
})

describe("double-face headers", () => {
  it("loads only the first face as a high-priority image on the card page", async () => {
    state.doubleFace = true
    state.images = true
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    const images = document.querySelectorAll("article button [data-image-face] img")
    expect(
      Array.from(images, (image) => [
        image.getAttribute("fetchpriority"),
        image.getAttribute("loading"),
      ]),
    ).toEqual([
      ["high", "eager"],
      [null, "lazy"],
    ])
  })

  it("shows each face's own name and preserves the back translation quality", async () => {
    state.doubleFace = true
    prefsStore.set({ uiLanguage: "zh-TW", nameDisplay: "translated" })
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    expect(screen.getByRole("heading", { level: 2, name: "Synthetic front" })).toBeVisible()
    expect(screen.getByRole("heading", { level: 2, name: "合成背面譯名" })).toBeVisible()
    expect(screen.getByRole("button", { name: "放大卡圖：合成背面譯名" })).toBeInTheDocument()
    expect(screen.getByText("待校對")).toBeVisible()
    expect(screen.getByText("依日文原文翻譯")).toBeVisible()
    // Each face has its own three cells; a face without attack or defense says so with a dash.
    expect(screen.getAllByRole("listitem", { name: "消費 2" })).toHaveLength(2)
    expect(screen.getAllByRole("listitem", { name: "攻擊力 —" })).toHaveLength(2)
    expect(screen.getAllByRole("listitem", { name: "生命值 —" })).toHaveLength(2)
  })
  it.each([
    {
      name: "walks the suggestion order, not the result order, from a suggestion",
      entry: { background: "?q=syn", source: "suggest", resultKey: "p:synthetic" },
      // The results put this card first; the suggestions put it last.
      previous: true,
      next: false,
    },
    {
      name: "finds the card's own cell when the list key names another printing",
      entry: { background: "?unit=card", source: "results", resultKey: "p:synthetic" },
      previous: true,
      next: true,
    },
  ])("$name", async ({ entry, previous, next }) => {
    state.summary = true
    state.order = [
      { key: "c:synthetic", printingId: "p:representative" },
      { key: "c:second", printingId: "p:second" },
    ]
    state.suggestions = [
      { cardId: "c:first", printingId: "p:first", cardNo: "BP-FIRST" },
      { cardId: "c:synthetic", printingId: "p:synthetic", cardNo: "BP-SYNTHETIC" },
    ]
    if (entry.source === "results")
      state.order = [{ key: "c:first", printingId: "p:first" }, ...state.order]
    prefsStore.set({ uiLanguage: "zh-TW" })
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: [{ pathname: "/cards/BP-SYNTHETIC", state: { ...entry, pages: 1 } }],
    })
    const button = (name: string) => screen.findByRole("button", { name })
    expect(await button("上一張")).toHaveProperty("disabled", !previous)
    expect(await button("下一張")).toHaveProperty("disabled", !next)
  })
  it("offers previous/next from the list order and enlarges the image in a dialog", async () => {
    state.doubleFace = true
    prefsStore.set({ uiLanguage: "zh-TW" })
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: [
        {
          pathname: "/cards/BP-SYNTHETIC",
          state: { background: "", source: "results", pages: 1, resultKey: "c:synthetic" },
        },
      ],
    })
    expect(screen.getByRole("button", { name: "上一張" })).toBeDisabled()
    expect(screen.getByRole("button", { name: "下一張" })).toBeEnabled()
    await userEvent.click(screen.getByRole("button", { name: "放大卡圖：Synthetic front" }))
    const dialog = screen.getByRole("dialog", { name: "Synthetic front" })
    expect(dialog).toBeVisible()
    await userEvent.click(screen.getByRole("button", { name: "關閉" }))
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
  })
})

describe("returning from printing changes", () => {
  it.each(["button", "browser"] as const)(
    "steps back through each printing to the same list entry using %s back",
    async (method) => {
      state.multiplePrintings = true
      const { router } = await renderRoutes(
        [
          { path: "/cards", element: <p>Synthetic list</p> },
          { path: "/cards/:cardNo/:slug?", ...card },
        ],
        { initialEntries: ["/cards?q=synthetic"] },
      )
      await act(() =>
        router.navigate("/cards?q=synthetic", {
          replace: true,
          state: { pages: 2, anchor: "c:anchor" },
        }),
      )
      const listKey = router.state.location.key
      await act(() =>
        router.navigate("/cards/BP-SYNTHETIC", {
          state: { background: "?q=synthetic", source: "results", pages: 2, resultKey: "c:anchor" },
        }),
      )
      await userEvent.click(screen.getByRole("link", { name: "BP-SECOND" }))
      await userEvent.click(screen.getByRole("link", { name: "BP-THIRD" }))
      expect(router.state.location.pathname).toBe("/cards/BP-THIRD")
      const back = async () => {
        if (method === "button")
          await userEvent.click(await screen.findByRole("button", { name: "返回" }))
        else
          await act(async () => {
            await router.navigate(-1)
          })
      }
      await back()
      expect(router.state.location.pathname).toContain("/cards/BP-SECOND")
      await back()
      await back()
      expect(router.state.location).toMatchObject({
        pathname: "/cards",
        search: "?q=synthetic",
        key: listKey,
        state: { pages: 2, anchor: "c:anchor" },
      })
    },
  )
})

describe("regional printing lists", () => {
  it("shows the pending and failed comparison in the printing section", async () => {
    state.summary = true
    state.comparisonPhase = "pending"
    prefsStore.set({ showOtherEdition: { jp: true, en: true } })
    const { router } = await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })

    expect(screen.getByRole("heading", { name: "Synthetic front" })).toBeVisible()
    const printings = within(screen.getByRole("region", { name: "版次" }))
    expect(printings.getByRole("status")).toHaveTextContent("正在載入另一版本資料…")
    expect(printings.queryByRole("alert")).not.toBeInTheDocument()

    state.comparisonPhase = "error"
    await act(async () => {
      await router.navigate("/cards/BP-SYNTHETIC?failed")
    })
    expect(printings.queryByRole("status")).not.toBeInTheDocument()
    expect(printings.getByRole("alert")).toHaveTextContent("另一版本資料載入失敗。")
    expect(printings.getByRole("button", { name: "重試" })).toBeVisible()
  })

  it("stops the current card's comparison while the next card is located", async () => {
    state.comparisonPhase = "pending"
    prefsStore.set({ showOtherEdition: { jp: true, en: true } })
    const { router } = await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    expect(screen.getByText("正在載入另一版本資料…")).toBeVisible()

    state.navigating = true
    await act(async () => {
      await router.navigate("/cards/BP-SYNTHETIC?next")
    })
    expect(screen.queryByText("正在載入另一版本資料…")).not.toBeInTheDocument()
    expect(state.comparisonStart).toBe(false)
  })

  it("keeps current printings when optional official-link reads fail with comparison off", async () => {
    state.multiplePrintings = true
    state.linkFailure = true
    state.printingsFailure = true
    state.credits = "none"
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })

    await waitFor(() => {
      expect(state.linkReads).toBeGreaterThan(0)
    })
    expect(screen.getByRole("heading", { name: "BP-SYNTHETIC" })).toBeVisible()
    const printings = within(screen.getByRole("region", { name: "版次" }))
    expect(printings.getByRole("list", { name: "JP" })).toBeVisible()
    expect(screen.queryByText("另一版本資料載入失敗。")).not.toBeInTheDocument()
    expect(screen.queryByText("正在載入另一版本資料…")).not.toBeInTheDocument()
  })

  it("labels printings by number, printed code, original manual name, or date", async () => {
    state.comparisonReady = true
    prefsStore.set({ showOtherEdition: { jp: true, en: true } })
    state.manualNameUnits = new Map([
      ["t:ep", { lang: "ja", text: " eP " }],
      ["t:evolution-point", { lang: "en", text: "EVOLUTION POINT" }],
      ["t:super-evolution-point", { lang: "en", text: "Super-Evolution Point" }],
      ["t:collab", { lang: "ja", text: "ガルミーユ×うどん" }],
      ["t:ambassador", { lang: "ja", text: "汐見梨沙" }],
      ["t:en-ambassador", { lang: "en", text: "DifferentFight" }],
    ])
    const unlisted = {
      card_no: "",
      card_no_state: "none",
      catalog_state: "unlisted",
      rarity_raw: "-",
    } as const
    state.printingRows = [
      { id: "p:synthetic", card_no: "BP-SYNTHETIC", rarity_raw: "-" },
      {
        ...unlisted,
        id: "p:code",
        int_id: 43,
        printed_code: "2024千葉-A",
        manual_name_unit_id: "t:ambassador",
        manual_available_on: "2024-03-30",
        manual_date_precision: "day" as const,
      },
      {
        ...unlisted,
        id: "p:day",
        int_id: 44,
        manual_name_unit_id: "t:ep",
        manual_available_on: "2023-11-25",
        manual_date_precision: "day" as const,
      },
      {
        ...unlisted,
        id: "p:month",
        int_id: 45,
        manual_name_unit_id: "t:evolution-point",
        manual_available_on: "2025-09",
        manual_date_precision: "month" as const,
        rarity_raw: "",
      },
      {
        ...unlisted,
        id: "p:no-number",
        int_id: 46,
        manual_name_unit_id: "t:super-evolution-point",
      },
      {
        ...unlisted,
        id: "p:collab",
        int_id: 47,
        manual_name_unit_id: "t:collab",
        manual_available_on: "2023-11-25",
        manual_date_precision: "day" as const,
      },
      { ...unlisted, id: "p:undated-name", int_id: 48, manual_name_unit_id: "t:ambassador" },
      {
        ...unlisted,
        id: "p:en-ambassador",
        region: "en",
        int_id: 49,
        manual_name_unit_id: "t:en-ambassador",
        manual_available_on: "2025-05",
        manual_date_precision: "month" as const,
      },
    ].map((row) => ({
      card_id: "c:synthetic",
      home_set_id: "BP-SYNTHETIC",
      region: "jp",
      premium: false,
      ...row,
    }))

    await renderRoutes([{ path: "/cards/:cardNo", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })

    const jp = within(await screen.findByRole("list", { name: "JP" }))
    expect(jp.getByRole("link", { name: "BP-SYNTHETIC" })).toHaveAttribute("aria-current", "page")
    expect(jp.getByRole("link", { name: "2024千葉-A" })).toBeVisible()
    expect(jp.getByRole("link", { name: "2023-11-25" })).toBeVisible()
    expect(jp.getByRole("link", { name: "2025-09" })).toBeVisible()
    expect(jp.getByRole("link", { name: "無卡號" })).toBeVisible()
    expect(jp.getByRole("link", { name: "ガルミーユ×うどん 2023" })).toBeVisible()
    expect(jp.getByRole("link", { name: "汐見梨沙" })).toBeVisible()
    const en = within(await screen.findByRole("list", { name: "EN" }))
    expect(en.getByRole("link", { name: "DifferentFight 2025" })).toBeVisible()
  })

  it("hides the other region and uses vocabulary labels for printing rarities", async () => {
    state.comparisonReady = true
    state.printingRows = [
      {
        id: "p:promo",
        card_id: "c:synthetic",
        region: "jp",
        card_no: "PR-299",
        rarity_code: "pr",
        premium: false,
      },
      {
        id: "p:en",
        card_id: "c:synthetic",
        region: "en",
        card_no: "BP01-053EN",
        rarity_code: "lg",
        premium: false,
      },
      {
        id: "p:sl",
        card_id: "c:synthetic",
        region: "jp",
        card_no: "BP01-SL09",
        rarity_code: "sl",
        premium: false,
      },
      {
        id: "p:reprint",
        card_id: "c:synthetic",
        region: "jp",
        card_no: "EBD02-005",
        rarity_code: "lg",
        premium: false,
      },
      {
        id: "p:synthetic",
        card_id: "c:synthetic",
        region: "jp",
        card_no: "BP01-053",
        rarity_code: "lg",
        premium: false,
      },
    ].map((row) => ({ ...row, home_set_id: "BP-SYNTHETIC" }))
    await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP01-053"],
    })
    const jp = screen.getByRole("list", { name: "JP" })
    expect(screen.queryByRole("list", { name: "EN" })).not.toBeInTheDocument()
    expect(
      within(jp)
        .getAllByRole("link")
        .map((link) => link.textContent),
    ).toEqual(["BP01-053 (傳說)", "EBD02-005 (傳說)", "BP01-SL09 (sl)", "PR-299 (pr)"])
    expect(within(jp).getByRole("link", { current: "page" })).toHaveTextContent("BP01-053 (傳說)")
    act(() => {
      prefsStore.set({ showOtherEdition: { ...prefsStore.get().showOtherEdition, jp: true } })
    })
    const en = screen.getByRole("list", { name: "EN" })
    expect(within(en).getByRole("link")).toHaveAttribute("href", "/cards/BP01-053EN")
    expect(within(en).getByRole("link")).toHaveTextContent("BP01-053EN (傳說)")
    act(() => {
      prefsStore.set({ showOtherEdition: { ...prefsStore.get().showOtherEdition, jp: false } })
    })
    expect(screen.queryByRole("list", { name: "EN" })).not.toBeInTheDocument()
    expect(screen.getByRole("list", { name: "JP" })).toBeInTheDocument()
  })
})

describe("route failures", () => {
  function Rejected({ kind }: { readonly kind: CardRouteError["kind"] }) {
    const { client, status } = useCardSnapshot()
    return (
      <CardView
        client={client}
        status={status}
        catalog={null}
        resolved={undefined}
        routeError={new CardRouteError(kind, "synthetic route failure")}
      />
    )
  }
  it.each<[CardRouteError["kind"], string]>([
    ["invalid", "找不到這個卡號"],
    ["not-found", "找不到這個卡號"],
    ["needs-update", "卡表需要更新"],
    ["reference", "無法定位卡片"],
  ])("a %s route shows %s", async (kind, heading) => {
    prefsStore.set({ uiLanguage: "zh-TW" })
    const element = (
      <ToastProvider>
        <Rejected kind={kind} />
      </ToastProvider>
    )
    await renderRoutes([{ path: "/cards/:cardNo", element }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
    })
    expect(screen.getByRole("heading", { level: 1, name: heading })).toBeVisible()
  })
})

describe("page layout", () => {
  it.each(["both", "translated", "original"] as const)(
    "a printing whose text is the shared revision shows one effect section (%s)",
    async (effectLanguage) => {
      state.available = true
      state.translated = true
      state.candidates = [{ printing_id: "p:synthetic", revision_id: "rev:synthetic" }]
      state.undated = []
      prefsStore.set({ uiLanguage: "zh-TW", effectLanguage })
      await renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
        initialEntries: ["/cards/BP-SYNTHETIC"],
      })
      expect(document.querySelectorAll('[data-field="effect"]')).toHaveLength(1)
      expect(document.querySelector("[data-wording-note]")).toBeNull()
    },
  )
})

describe("the external links block", () => {
  const open = (language: "zh-TW" | "ja" | "en") =>
    renderRoutes([{ path: "/cards/:cardNo/:slug?", ...card }], {
      initialEntries: ["/cards/BP-SYNTHETIC"],
      language,
    })

  it.each([
    ["zh-TW", "外部連結", "數位版"],
    ["ja", "外部リンク", "デジタル版"],
    ["en", "External links", "Digital"],
  ] as const)(
    "shows the digital section in %s for a card with no checked links",
    async (language, title, heading) => {
      prefsStore.set({ uiLanguage: language })
      await open(language)
      const section = await screen.findByRole("region", { name: title })
      expect(within(section).getByRole("heading", { name: heading })).toBeVisible()
    },
  )

  it("hides the section when the setting is off", async () => {
    state.originalName = true
    state.doubleFace = true
    prefsStore.set({ showDigitalLinks: false })
    await open("zh-TW")
    await screen.findAllByRole("heading", { level: 2, name: "Synthetic original name" })
    expect(screen.queryByRole("region", { name: "外部連結" })).not.toBeInTheDocument()
  })
})

describe("a printing the official database does not list", () => {
  const open = (language: "zh-TW" | "ja" | "en" = "zh-TW") =>
    renderRoutes([{ path: "/cards/_provisional/:intId", ...card }], {
      initialEntries: ["/cards/_provisional/42"],
      language,
    })

  it.each([
    [
      "zh-TW",
      "官方資料庫未收錄",
      "官方卡表沒有收錄這張卡；卡名與卡圖依實卡或官方宣傳整理",
      "無卡號",
    ],
    [
      "ja",
      "公式データベース未収録",
      "公式カードリストに掲載されていないカードです。カード名と画像は実物または公式の告知をもとに整理しています",
      "番号なし",
    ],
    [
      "en",
      "Not in official card database",
      "The official card list doesn't include this card; its name and image come from the physical card or official announcements",
      "No card number",
    ],
  ] as const)(
    "names the card, tags it beside the name and has no number in %s",
    async (language, badge, hint, noNumber) => {
      state.unlisted = { printedCode: null, references: [] }
      await open(language)
      const heading = await screen.findByRole("heading", { level: 2 })
      expect(heading).toHaveTextContent("ガルミーユ×うどん")
      expect(screen.getByText("ep", { exact: true })).toBeVisible()
      // The tag shares the name's row and explains itself on hover.
      const tag = screen.getByText(badge)
      expect(tag.closest("div")).toBe(heading.parentElement?.parentElement)
      expect(tag.parentElement).toHaveAttribute("title", hint)
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(noNumber)
    },
  )

  it.each([
    ["2025-07-03", "day"],
    ["2025-09", "month"],
    [null, "unknown"],
  ] as const)("shows the manual release date %s in the card metadata", async (date, precision) => {
    state.unlisted = { printedCode: null, references: [], date, precision }
    await open()
    await screen.findByRole("heading", { level: 2 })
    if (date === null) expect(screen.queryByText(/發行日/)).not.toBeInTheDocument()
    else expect(screen.getByText(date, { selector: "time" })).toHaveAttribute("datetime", date)
  })

  it("shows the code printed on the face where the number goes", async () => {
    state.unlisted = { printedCode: "2024千葉-A", references: [] }
    await open()
    expect(await screen.findByRole("heading", { level: 1 })).toHaveTextContent("2024千葉-A")
  })

  it("lists only its public sources, labelled by where they point", async () => {
    state.unlisted = {
      printedCode: null,
      references: [
        "https://x.com/bo_tcg_event/status/1855883163387695327",
        "https://shadowverse-evolve.com/news/post-234/",
        "https://www.youtube.com/watch?v=abc",
      ],
    }
    await open()
    const section = await screen.findByRole("region", { name: "外部連結" })
    expect(within(section).getByText("來源")).toBeVisible()
    expect(
      within(section)
        .getAllByRole("link")
        .map((link) => [link.textContent.replace("（另開分頁）", ""), link.getAttribute("href")]),
    ).toEqual([
      ["X @bo_tcg_event", "https://x.com/bo_tcg_event/status/1855883163387695327"],
      ["shadowverse-evolve.com", "https://shadowverse-evolve.com/news/post-234/"],
      ["YouTube", "https://www.youtube.com/watch?v=abc"],
    ])
    expect(within(section).queryByText("數位版")).not.toBeInTheDocument()
    expect(within(section).queryByText("官方卡片頁")).not.toBeInTheDocument()
  })
})
