import { useState } from "react"
import { useTranslation } from "react-i18next"

import { Button } from "../../components/ui/Button"
import { Link } from "../../components/ui/Link"
import { Notice } from "../../components/ui/Notice"
import { duplicateDeck } from "../../domain/deck/model"
import { cloudCopyName } from "../../domain/deck/share"
import { deckSaveMessage, decksStore, type DeckSync } from "../../settings"

const STATUS = {
  ready: "ready",
  saving: "saving",
  error: "error",
  importing: "importing",
  "import-error": "importError",
  "import-full": "importFull",
  "import-skipped": "importSkipped",
  "session-expired": "sessionExpired",
  conflict: "conflict",
} as const

export function DeckSyncStatus({ sync }: { readonly sync: DeckSync }) {
  const { t } = useTranslation()
  const [saving, setSaving] = useState(false)
  const [copyError, setCopyError] = useState<{ readonly error: unknown } | null>(null)
  const warning =
    sync.status === "error" ||
    sync.status === "import-error" ||
    sync.status === "import-full" ||
    sync.status === "import-skipped" ||
    sync.status === "conflict" ||
    sync.status === "session-expired"
  return (
    <div className="flex flex-col gap-2">
      {warning ? (
        <Notice
          tone="warning"
          role="status"
          actions={
            sync.status === "session-expired" ? (
              <Link to="/account" target="_blank" rel="noopener noreferrer">
                {t("account.login.signIn")}
              </Link>
            ) : sync.status !== "import-skipped" ? (
              <Button
                onClick={() => {
                  void decksStore.retrySync()
                }}
              >
                {t("status.retry")}
              </Button>
            ) : undefined
          }
        >
          {t(`decks.cloud.${STATUS[sync.status]}`)}
        </Notice>
      ) : (
        <p role="status" className="text-13 text-text-2">
          {t(`decks.cloud.${STATUS[sync.status]}`)}
        </p>
      )}
      {sync.drafts.map((deck) => (
        <Notice
          key={deck.id}
          tone="warning"
          actions={
            <div className="flex flex-wrap gap-2">
              <Button
                disabled={saving || sync.status === "session-expired"}
                onClick={() => {
                  setSaving(true)
                  setCopyError(null)
                  const copy = duplicateDeck(
                    deck,
                    cloudCopyName(deck.name, t("decks.copySuffix")),
                    new Date(),
                  )
                  decksStore
                    .save(copy)
                    .then(
                      () => {
                        decksStore.clearDraft(deck.id)
                      },
                      (error: unknown) => {
                        decksStore.clearDraft(copy.id)
                        setCopyError({ error })
                      },
                    )
                    .finally(() => {
                      setSaving(false)
                    })
                }}
              >
                {t("decks.cloud.saveCopy")}
              </Button>
              <Button
                disabled={saving}
                variant="ghost"
                onClick={() => {
                  decksStore.clearDraft(deck.id)
                }}
              >
                {t("decks.cloud.discard")}
              </Button>
            </div>
          }
        >
          {t("decks.cloud.draft", { name: deck.name })}
        </Notice>
      ))}
      {copyError && (
        <Notice tone="danger" role="alert">
          {deckSaveMessage(t, copyError.error)}
        </Notice>
      )}
    </div>
  )
}
