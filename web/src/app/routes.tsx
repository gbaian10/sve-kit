import { redirect, type RouteObject } from "react-router"

import { ADMIN_REPORTS_PAGE } from "../domain/card-report"
import { CardPage } from "../pages/card/CardPage"
import { CardsPage } from "../pages/cards/CardsPage"
import { HomePage } from "../pages/home/HomePage"
import { AppShell } from "./AppShell"
import { loadAccount, loadDecks, loadRules, loadRulesLayout, loadSettings } from "./route-preload"

const loadNotFound = async () => ({
  Component: (await import("../pages/not-found/NotFoundPage")).NotFoundPage,
})

// Route table from docs/web/architecture.md §2. Card is a sibling of Cards on purpose: the
// overlay/full-page choice is made from location.state, not from nesting.
export const routes: RouteObject[] = [
  {
    path: ADMIN_REPORTS_PAGE,
    hydrateFallbackElement: <></>,
    lazy: async () => {
      const [review, handlers] = await Promise.all([
        import("../pages/admin/CardReportReviewPage"),
        import("../pages/admin/report-route"),
      ])
      return {
        Component: review.CardReportReviewPage,
        loader: handlers.cardReportReviewLoader,
        action: handlers.cardReportReviewAction,
      }
    },
  },
  {
    path: "/",
    Component: AppShell,
    hydrateFallbackElement: <></>,
    children: [
      { index: true, Component: HomePage },
      { path: "cards", Component: CardsPage },
      { path: "cards/_provisional/:intId", Component: CardPage },
      { path: "cards/unimplemented", lazy: loadNotFound },
      {
        path: "cards/scan",
        lazy: async () => ({ Component: (await import("../pages/scan/ScanPage")).ScanPage }),
      },
      {
        path: "cards/scan/deck",
        lazy: async () => ({
          Component: (await import("../pages/scan/DeckScanPage")).DeckScanPage,
        }),
      },
      {
        path: "cards/scan/models",
        lazy: async () => ({
          Component: (await import("../pages/scan/ScanModelsPage")).ScanModelsPage,
        }),
      },
      { path: "cards/:cardNo/:slug?", Component: CardPage },
      {
        path: "sets",
        lazy: async () => ({ Component: (await import("../pages/sets/SetsPage")).SetsPage }),
      },
      {
        path: "sets/:code",
        loader: ({ params, request }) => {
          const url = new URL(request.url)
          url.searchParams.set("set", (params["code"] ?? "").toLowerCase())
          return redirect(`/cards${url.search}${url.hash}`)
        },
      },
      { path: "account", lazy: loadAccount },
      { path: "settings", lazy: loadSettings },
      { path: "decks", lazy: loadDecks },
      {
        path: "decks/import",
        lazy: async () => ({
          Component: (await import("../pages/decks/DeckImportPage")).DeckImportPage,
        }),
      },
      ...(SVE_PRICES_ENABLED
        ? [
            {
              path: "decks/prices",
              lazy: async () => ({
                Component: (await import("../prices/deck/DeckPricesPage")).DeckPricesPage,
              }),
            },
          ]
        : []),
      {
        path: "decks/:deckId",
        lazy: async () => ({
          Component: (await import("../pages/decks/DeckBuilderPage")).DeckBuilderPage,
        }),
      },
      {
        path: "rules",
        lazy: loadRulesLayout,
        children: [
          { index: true, lazy: loadRules },
          {
            path: "errata",
            lazy: async () => ({
              Component: (await import("../pages/rules/ErrataPage")).ErrataPage,
            }),
          },
        ],
      },
      {
        path: "errata",
        lazy: async () => ({
          Component: (await import("../pages/rules/ErrataRedirect")).ErrataRedirect,
        }),
      },
      { path: "*", lazy: loadNotFound },
    ],
  },
  // The battle screen fills the window: it is not a page inside the shell. It exists in dev builds
  // only; the variable is read here, in place, so that a build without it drops the page's code.
  ...(import.meta.env.VITE_DEV_ONLY_PLAY === "1"
    ? [
        {
          path: "/play",
          lazy: async () => ({ Component: (await import("../pages/play/PlayPage")).PlayPage }),
        },
      ]
    : []),
]
