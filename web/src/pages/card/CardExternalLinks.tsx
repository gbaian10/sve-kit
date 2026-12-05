import { ExternalLink } from "lucide-react"
import { useEffect, useState } from "react"
import { useTranslation } from "react-i18next"

import { afterPaint } from "../../app/snapshot"
import { Badge } from "../../components/ui/Badge"
import { Button } from "../../components/ui/Button"
import {
  arrayValue,
  type Catalog,
  type DigitalLink,
  digitalLinkUrl,
  isUnlistedPrinting,
  loadCardDigitalLinks,
  type OfficialCardLink,
  officialCardLinks,
  otherOfficialCardLink,
  type SnapshotClient,
} from "../../data"
import { externalHttpsUrl } from "../../domain/external-url"
import { currentUiLanguage } from "../../i18n"
import { usePrefs } from "../../settings"
import { referenceLabel } from "./reference-links"

interface LinksState {
  readonly key: string
  readonly links?: readonly DigitalLink[]
  readonly failed?: boolean
}

function useDigitalLinks(
  client: SnapshotClient,
  catalog: Catalog,
  cardId: string,
  attempt: number,
): LinksState | undefined {
  const snapshot = client.snapshot()
  const homeSetId = catalog.index.card(cardId)?.["home_set_id"]
  const key = JSON.stringify([client.base, snapshot?.manifestHash ?? null, cardId, attempt])
  const [state, setState] = useState<LinksState>()
  // Keyed by the manifest hash rather than the snapshot object, so a client that builds its
  // snapshot view per call does not restart the read on every render.
  useEffect(() => {
    const current = client.snapshot()
    if (!current || typeof homeSetId !== "string") return
    let active = true
    void loadCardDigitalLinks(client, current, cardId, homeSetId).then(
      (links) => {
        if (active) setState({ key, links })
      },
      () => {
        if (active) setState({ key, failed: true })
      },
    )
    return () => {
      active = false
    }
  }, [client, homeSetId, cardId, key])
  // Without a snapshot or a known card there is nothing to read, and nothing was checked either.
  if (!snapshot || typeof homeSetId !== "string") return { key, links: [] }
  return state?.key === key ? state : undefined
}

function LinkRows({
  client,
  links,
}: {
  readonly client: SnapshotClient
  readonly links: readonly DigitalLink[]
}) {
  const { t } = useTranslation()
  const uiLanguage = currentUiLanguage(usePrefs().uiLanguage)
  const config = client.snapshot()?.config
  const sameGame = (link: DigitalLink) => links.filter(({ game }) => game === link.game)
  return (
    <ul className="space-y-1.5">
      {links.map((link) => {
        const siblings = sameGame(link)
        const name = t(`digital.game.${link.game}`)
        const label =
          siblings.length > 1
            ? t("digital.numbered", { name, n: siblings.indexOf(link) + 1 })
            : name
        const url = config ? digitalLinkUrl(config, link, uiLanguage) : undefined
        return (
          <li
            key={`${link.game}:${link.officialId}`}
            className="flex flex-wrap items-center gap-x-2 gap-y-1 text-14"
          >
            <span className="text-13 text-text-2 md:w-44 md:shrink-0">
              {t(`digital.generation.${link.game}`)}
            </span>
            <Badge tone={link.relation === "same_card" ? "neutral" : "info"}>
              {t(`digital.relation.${link.relation}`)}
            </Badge>
            {url ? (
              <a
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1 text-accent-text underline-offset-2 hover:underline"
              >
                {label}
                <ExternalLink className="size-3.5" aria-hidden="true" />
                <span className="sr-only">{t("digital.newTab")}</span>
              </a>
            ) : (
              <span>{label}</span>
            )}
          </li>
        )
      })}
    </ul>
  )
}

function OfficialLinkRows({ links }: { readonly links: readonly OfficialCardLink[] }) {
  const { t } = useTranslation()
  return (
    <ul className="space-y-1.5">
      {links.map((link) => {
        const href = externalHttpsUrl(link.url)
        if (!href) return null
        return (
          <li key={link.region} className="flex flex-wrap items-center gap-x-2 gap-y-1 text-14">
            <a
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 text-accent-text underline-offset-2 hover:underline"
            >
              {t(`digital.official.${link.region}`)}
              <ExternalLink className="size-3.5" aria-hidden="true" />
              <span className="sr-only">{t("digital.newTab")}</span>
            </a>
          </li>
        )
      })}
    </ul>
  )
}

/** An unlisted printing has no official page or digital counterpart; only its public sources. */
function SourceLinks({ urls }: { readonly urls: readonly string[] }) {
  const { t } = useTranslation()
  const links = urls.flatMap((url) => externalHttpsUrl(url) ?? [])
  if (links.length === 0) return null
  return (
    <section className="mt-6" aria-label={t("digital.sectionTitle")}>
      <h3 className="text-13 font-semibold text-text-3">{t("digital.sectionTitle")}</h3>
      <div className="mt-1.5 rounded-control border border-border p-2.5">
        <h4 className="mb-1.5 text-12 text-text-3">{t("digital.sources")}</h4>
        <ul className="space-y-1.5">
          {links.map((url) => (
            <li key={url} className="text-14">
              <a
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1 text-accent-text underline-offset-2 hover:underline"
              >
                {referenceLabel(url)}
                <ExternalLink className="size-3.5" aria-hidden="true" />
                <span className="sr-only">{t("digital.newTab")}</span>
              </a>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function DigitalLinks({
  client,
  catalog,
  cardId,
}: {
  readonly client: SnapshotClient
  readonly catalog: Catalog
  readonly cardId: string
}) {
  const { t } = useTranslation()
  const [attempt, setAttempt] = useState(0)
  const state = useDigitalLinks(client, catalog, cardId, attempt)
  if (!state) return <p className="text-13 text-text-3">{t("digital.loading")}</p>
  if (state.failed)
    return (
      <div className="flex flex-wrap items-center gap-2 text-13 text-text-3">
        <span>{t("digital.failed")}</span>
        <Button
          onClick={() => {
            setAttempt(attempt + 1)
          }}
        >
          {t("status.retry")}
        </Button>
      </div>
    )
  // An empty coverage list means nobody has checked this card yet, not that it has no counterpart.
  return state.links?.length ? (
    <LinkRows client={client} links={state.links} />
  ) : (
    <p className="text-13 text-text-3">{t("digital.unchecked")}</p>
  )
}

export function CardExternalLinks({
  client,
  catalog,
  cardId,
  printingId,
  region,
  otherCatalog,
  pending = false,
}: {
  readonly client: SnapshotClient
  readonly catalog: Catalog
  readonly cardId: string
  readonly printingId: string
  readonly region: "jp" | "en"
  readonly otherCatalog?: Catalog | undefined
  readonly pending?: boolean
}) {
  const { t } = useTranslation()
  const { showDigitalLinks } = usePrefs()
  const printing = catalog.index.printing(printingId)
  const unlisted = isUnlistedPrinting(printing)
  const manifestHash = client.snapshot()?.manifestHash
  const linkKey = JSON.stringify([client.base, manifestHash, cardId, region])
  const [otherLink, setOtherLink] = useState<{ key: string; link: OfficialCardLink }>()
  useEffect(() => {
    const source = client.snapshot()
    if (!source || !client.cardLocation || unlisted || pending) return
    const abort = new AbortController()
    const cancel = afterPaint(() => {
      void otherOfficialCardLink(client, source, cardId, region, abort.signal).then(
        (link) => {
          if (link && !abort.signal.aborted) setOtherLink({ key: linkKey, link })
        },
        () => {},
      )
    })
    return () => {
      abort.abort()
      cancel()
    }
  }, [client, cardId, linkKey, pending, region, unlisted])
  if (unlisted)
    return (
      <SourceLinks
        urls={arrayValue(printing?.["reference_urls"] ?? []).filter(
          (url): url is string => typeof url === "string",
        )}
      />
    )
  const localLinks = officialCardLinks(catalog, cardId, printingId, region)
  const counterpart =
    otherLink?.key === linkKey
      ? otherLink.link
      : otherCatalog &&
        officialCardLinks(otherCatalog, cardId, printingId, region).find(
          (link) => link.region !== region,
        )
  const officialLinks = counterpart
    ? [...localLinks.filter((link) => link.region === region), counterpart]
    : localLinks
  if (!showDigitalLinks && officialLinks.length === 0) return null
  return (
    <section className="mt-6" aria-label={t("digital.sectionTitle")}>
      <h3 className="text-13 font-semibold text-text-3">{t("digital.sectionTitle")}</h3>
      <div className="mt-1.5 rounded-control border border-border p-2.5">
        {officialLinks.length > 0 && (
          <div className={showDigitalLinks ? "mb-2.5" : undefined}>
            <h4 className="mb-1.5 text-12 text-text-3">{t("digital.officialHeading")}</h4>
            <OfficialLinkRows links={officialLinks} />
          </div>
        )}
        {showDigitalLinks && (
          <>
            <h4 className="mb-1.5 text-12 text-text-3">{t("digital.heading")}</h4>
            <DigitalLinks client={client} catalog={catalog} cardId={cardId} />
          </>
        )}
      </div>
    </section>
  )
}
