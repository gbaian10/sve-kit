import {
  captureException,
  init,
  reactRouterBrowserTracingIntegration,
  wrapCreateBrowserRouter,
} from "@sentry/react"
import {
  createBrowserRouter,
  createRoutesFromChildren,
  matchRoutes,
  useLocation,
  useNavigationType,
} from "react-router"

import {
  scrubSentryBreadcrumb,
  scrubSentryError,
  scrubSentrySpan,
  sentryDataCollection,
  sentryPrivacyIntegration,
} from "./sentry-privacy"
import { SITE_BUILD } from "./site-build"

if (SITE_BUILD.deploy !== "local") {
  init({
    dsn: "https://04ea53b517f8b547e0240c2b7f3aa6ba@o4512521393340416.ingest.us.sentry.io/4512521402843136",
    environment: SITE_BUILD.deploy,
    release: SITE_BUILD.commit,
    dataCollection: sentryDataCollection,
    sendClientReports: false,
    traceLifecycle: "stream",
    // Redact complete tokens and URLs before limiting diagnostic text.
    maxValueLength: 0,
    tracesSampleRate: import.meta.env.SVE_SENTRY_SAMPLE_RATE,
    // Sentry only matches this pathname against a resolved same-origin request.
    tracePropagationTargets: [/^\/(?!\/)/],
    transportOptions: { fetchOptions: { referrerPolicy: "no-referrer" } },
    integrations: (defaults) => [
      ...defaults.filter(({ name }) => !["BrowserSession", "Console"].includes(name)),
      sentryPrivacyIntegration,
      reactRouterBrowserTracingIntegration({
        useLocation,
        useNavigationType,
        createRoutesFromChildren,
        matchRoutes,
      }),
    ],
    beforeBreadcrumb: scrubSentryBreadcrumb,
    beforeSend: scrubSentryError,
    beforeSendSpan: (span) => scrubSentrySpan(span, window.location.origin),
  })
}

export const createSiteRouter =
  SITE_BUILD.deploy === "local" ? createBrowserRouter : wrapCreateBrowserRouter(createBrowserRouter)

const reportException = (error: unknown) => {
  captureException(error, { mechanism: { handled: false } })
}

export const reportRouterError = SITE_BUILD.deploy === "local" ? undefined : reportException
