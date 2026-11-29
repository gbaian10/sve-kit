import { useState } from "react"
import { useTranslation } from "react-i18next"

import { Button } from "../../components/ui/Button"
import { Link } from "../../components/ui/Link"
import { Notice } from "../../components/ui/Notice"
import { duplicateDeck } from "../../domain/deck/model"
import { decksStore, type DeckSync } from "../../settings"

const STATUS = {
  ready: "ready",
  saving: "saving",
  error: "error",
  importing: "importing",
  "import-error": "importError",
  "import-full": "importFull",
  "session-expired": "sessionExpired",
  conflict: "conflict",
} as const

export function DeckSyncStatus({ sync }: { readonly sync: DeckSync }) {
  const { t } = useTranslation()
  const [saving, setSaving] = useState(false)
  const [copyError, setCopyError] = useState(false)
  const warning =
    sync.status === "error" ||
    sync.status === "import-error" ||
    sync.status === "import-full" ||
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
            ) : (
              <Button
                onClick={() => {
                  void decksStore.retrySync()
                }}
              >
                {t("status.retry")}
              </Button>
            )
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
                  setCopyError(false)
                  const copy = duplicateDeck(
                    deck,
                    t("decks.copyName", { name: deck.name }),
                    new Date(),
                  )
                  decksStore
                    .save(copy)
                    .then(
                      () => {
                        decksStore.clearDraft(deck.id)
                      },
                      () => {
                        decksStore.clearDraft(copy.id)
                        setCopyError(true)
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
          {t("decks.saveFailed")}
        </Notice>
      )}
    </div>
  )
}
