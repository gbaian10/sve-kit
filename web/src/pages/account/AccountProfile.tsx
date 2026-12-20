import { useId, useState } from "react"
import { useTranslation } from "react-i18next"

import { Button } from "../../components/ui/Button"
import { Notice } from "../../components/ui/Notice"
import { normalizedNickname } from "../../domain/accounts"

export function AccountProfile({
  nickname,
  working,
  onSave,
  error,
}: {
  readonly nickname: string
  readonly working: boolean
  readonly onSave: (nickname: string) => Promise<boolean>
  readonly error: string | undefined
}) {
  const { t } = useTranslation()
  const hintId = useId()
  const [draft, setDraft] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)
  const value = normalizedNickname(draft ?? nickname)
  const validChange = value !== null && value !== nickname
  return (
    <section className="flex flex-col gap-3 rounded-block border border-border bg-surface-1 p-5 md:p-6">
      <h2 className="text-18 font-semibold">{t("account.profile.title")}</h2>
      <form
        className="flex flex-wrap items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault()
          if (working || !validChange) return
          void onSave(value).then((success) => {
            if (success) {
              setDraft(null)
              setSaved(true)
            }
          })
        }}
      >
        <label className="flex min-w-0 flex-1 flex-col gap-1 text-13 text-text-2">
          {t("account.profile.nickname")}
          <input
            // eslint-disable-next-line jsx-a11y/autocomplete-valid -- HTML allows nickname for a display name.
            autoComplete="nickname"
            aria-describedby={hintId}
            aria-invalid={value === null}
            className="h-11 min-w-0 rounded-button border border-border bg-surface-1 px-3 text-15 text-text-1"
            disabled={working}
            value={draft ?? nickname}
            onChange={(event) => {
              setDraft(event.target.value)
              setSaved(false)
            }}
          />
        </label>
        <Button type="submit" disabled={working || !validChange}>
          {t("account.profile.save")}
        </Button>
      </form>
      <p id={hintId} className="text-13 text-text-2">
        {value === null ? t("account.profile.invalid") : t("account.profile.hint")}
      </p>
      {error ? (
        <Notice tone="danger" role="alert">
          {error}
        </Notice>
      ) : (
        saved && (
          <span role="status" className="text-13 text-text-2">
            {t("account.profile.saved")}
          </span>
        )
      )}
    </section>
  )
}
