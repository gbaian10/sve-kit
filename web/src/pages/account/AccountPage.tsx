import { Download, Link2, LogOut, ShieldCheck, Trash2, UserRound } from "lucide-react"
import { useEffect, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { useSearchParams } from "react-router"

import { DiscordSignInMark, GoogleSignInMark } from "../../assets/sign-in/provider-marks"
import { Button } from "../../components/ui/Button"
import { cn } from "../../components/ui/cn"
import { Dialog } from "../../components/ui/Dialog"
import { Link } from "../../components/ui/Link"
import { Notice } from "../../components/ui/Notice"
import { accountApi, AccountRequestError, type AccountSession } from "../../data"
import {
  ACCOUNT_DELETE_CONFIRMATION,
  AUTH_PATH,
  type Provider,
  PROVIDERS,
} from "../../domain/accounts"
import { nonEmpty } from "../../domain/non-empty"
import { accountSession, forgetAccount, useDecks } from "../../settings"
import { DeckSyncStatus } from "../decks/DeckSyncStatus"
import { PageTitle } from "../PageTitle"
import { AccountProfile } from "./AccountProfile"
import signIn from "./sign-in.module.css"

const PROVIDER_NAME = { google: "Google", discord: "Discord" } as const
const RESULT = {
  "signed-in": "signedIn",
  linked: "linked",
  "link-conflict": "linkConflict",
  state: "stateError",
  session: "stateError",
  cancelled: "cancelled",
  provider: "failed",
  unavailable: "unavailable",
  rate: "rateLimited",
} as const

type ActionArea = "account" | "unlink" | "profile"

function actionErrorKey(error: unknown, area: ActionArea) {
  if (error instanceof AccountRequestError) {
    if (error.status === 401) return "account.login.signInRequired"
    if (error.status === 403) return "account.login.requestRejected"
    if (error.status === 429) return "account.login.rateLimited"
    if (error.status === 503) return "account.login.serviceUnavailable"
    if (area === "unlink" && error.status === 404) return "account.login.unlinkMissing"
    if (area === "unlink" && error.status === 409) return "account.login.unlinkLast"
    if (area === "profile" && error.status === 400) return "account.profile.invalid"
  }
  return area === "unlink" ? "account.login.unlinkFailed" : "account.login.failed"
}

function ProviderSignIn({ provider }: { readonly provider: Provider }) {
  const { t } = useTranslation()
  const google = provider === "google"
  return (
    <form action={`${AUTH_PATH}/${provider}/login`} method="post">
      <button
        type="submit"
        data-sign-in-provider={provider}
        className={cn(signIn["button"], google ? signIn["google"] : signIn["discord"])}
      >
        {google ? <GoogleSignInMark /> : <DiscordSignInMark />}
        {google ? t("account.login.google") : t("account.login.discord")}
      </button>
    </form>
  )
}

function ProviderLink({
  provider,
  owner,
}: {
  readonly provider: Provider
  readonly owner: string
}) {
  const { t } = useTranslation()
  return (
    <form
      action={`${AUTH_PATH}/${provider}/link?account=${encodeURIComponent(owner)}`}
      method="post"
    >
      <Button type="submit" className="w-full">
        <Link2 aria-hidden="true" className="size-4" />
        {t("account.login.connect", { provider: PROVIDER_NAME[provider] })}
      </Button>
    </form>
  )
}

function saveExport(data: unknown) {
  const url = URL.createObjectURL(
    new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }),
  )
  const link = document.createElement("a")
  link.href = url
  link.download = "sve-kit-account.json"
  link.click()
  setTimeout(() => {
    URL.revokeObjectURL(url)
  }, 1000)
}

export function AccountPage() {
  const { t } = useTranslation()
  const [params] = useSearchParams()
  const [session, setSession] = useState<AccountSession>()
  const [loadingError, setLoadingError] = useState(false)
  const [actionError, setActionError] = useState<{
    area: ActionArea
    key: ReturnType<typeof actionErrorKey>
  }>()
  const [working, setWorking] = useState(false)
  const [deleteText, setDeleteText] = useState<string | null>(null)
  const deleteHintId = useId()
  const result = params.get("result")
  const message =
    result !== null && Object.hasOwn(RESULT, result) ? RESULT[result as keyof typeof RESULT] : null
  const decks = useDecks()
  const refresh = async (invalidate = false) => {
    setLoadingError(false)
    try {
      setSession(await accountSession(invalidate))
    } catch {
      setLoadingError(true)
    }
  }
  useEffect(() => {
    let active = true
    accountSession().then(
      (current) => {
        if (active) setSession(current)
      },
      () => {
        if (active) setLoadingError(true)
      },
    )
    return () => {
      active = false
    }
  }, [])

  const account = session?.account
  const act = async (work: () => Promise<void>, area: ActionArea = "account") => {
    setWorking(true)
    setActionError(undefined)
    try {
      await work()
      return true
    } catch (error) {
      setActionError({ area, key: actionErrorKey(error, area) })
      return false
    } finally {
      setWorking(false)
    }
  }
  const closeDelete = () => {
    if (working) return
    setDeleteText(null)
    setActionError(undefined)
  }
  const signOut = async (confirmation?: string) => {
    if (!account) return
    await (confirmation === undefined
      ? accountApi.logout(account.id)
      : accountApi.delete(account.id, confirmation))
    forgetAccount()
    window.location.assign("/account")
  }

  return (
    <div className="mx-auto flex w-full max-w-2xl flex-col gap-4 pb-8">
      <PageTitle>{t("account.login.title")}</PageTitle>
      {message !== null && (
        <Notice
          tone={result === "signed-in" || result === "linked" ? "success" : "warning"}
          role="status"
        >
          {t(`account.login.${message}`)}
        </Notice>
      )}
      {loadingError && (
        <Notice
          tone="warning"
          role="alert"
          actions={
            <Button
              onClick={() => {
                void refresh(true)
              }}
            >
              {t("status.retry")}
            </Button>
          }
        >
          {t("account.login.failed")}
        </Notice>
      )}
      {session === undefined && !loadingError && <p role="status">{t("account.login.loading")}</p>}
      {session !== undefined && !account && (
        <section className="flex flex-col gap-4 rounded-block border border-border bg-surface-1 p-5 md:p-6">
          <div className="flex items-center gap-3">
            <span className="grid size-11 shrink-0 place-items-center rounded-full bg-accent-soft text-accent-text">
              <UserRound aria-hidden="true" className="size-5" />
            </span>
            <h2 className="text-20 font-semibold">{t("account.login.signIn")}</h2>
          </div>
          <p className="text-14 text-text-2">{t("account.login.signInHint")}</p>
          {session.providers.length === 0 ? (
            <Notice tone="info">{t("account.login.unavailable")}</Notice>
          ) : (
            <div className="grid gap-2 md:grid-cols-2">
              {session.providers.map((provider) => (
                <ProviderSignIn key={provider} provider={provider} />
              ))}
            </div>
          )}
          <Link to="/decks" className="self-start text-14">
            {t("account.login.continueLocal")}
          </Link>
        </section>
      )}
      {account && (
        <>
          {decks.cloud && decks.cloud.status !== "ready" && <DeckSyncStatus sync={decks.cloud} />}
          <AccountProfile
            key={account.id}
            nickname={account.nickname}
            working={working}
            error={actionError?.area === "profile" ? t(actionError.key) : undefined}
            onSave={(nickname) =>
              act(async () => {
                const updated = await accountApi.saveNickname(account.id, nickname)
                setSession({ ...session, account: { ...account, nickname: updated.nickname } })
                await refresh(true)
              }, "profile")
            }
          />
          <section className="flex flex-col gap-3 rounded-block border border-border bg-surface-1 p-5 md:p-6">
            <h2 className="flex items-center gap-2 text-18 font-semibold">
              <ShieldCheck aria-hidden="true" className="size-5 text-accent-text" />
              {t("account.login.methods")}
            </h2>
            <ul className="divide-y divide-border">
              {PROVIDERS.map((provider) => {
                const identity = account.identities.find((item) => item.provider === provider)
                return (
                  <li
                    className="flex flex-wrap items-center justify-between gap-2 py-3"
                    key={provider}
                  >
                    <div className="min-w-0">
                      <p className="text-15 font-semibold">{PROVIDER_NAME[provider]}</p>
                      <p className="text-13 break-all text-text-2">
                        {identity
                          ? (nonEmpty(identity.name) ??
                            nonEmpty(identity.email) ??
                            t("account.login.linked"))
                          : t("account.login.notLinked")}
                      </p>
                    </div>
                    {identity ? (
                      <Button
                        disabled={working || account.identities.length < 2}
                        onClick={() => {
                          void act(async () => {
                            await accountApi.unlink(account.id, provider)
                            await refresh(true)
                          }, "unlink")
                        }}
                      >
                        {t("account.login.disconnect")}
                      </Button>
                    ) : (
                      session.providers.includes(provider) && (
                        <ProviderLink provider={provider} owner={account.id} />
                      )
                    )}
                  </li>
                )
              })}
            </ul>
            <p className="text-13 text-text-2">{t("account.login.keepOne")}</p>
            {actionError?.area === "unlink" && (
              <Notice tone="danger" role="alert">
                {t(actionError.key)}
              </Notice>
            )}
          </section>
          <section className="flex flex-col gap-3 rounded-block border border-border bg-surface-1 p-5 md:p-6">
            <h2 className="text-18 font-semibold">{t("account.login.data")}</h2>
            <div className="flex flex-wrap gap-2">
              <Button
                disabled={working}
                onClick={() => {
                  void act(async () => {
                    saveExport(await accountApi.export(account.id))
                  })
                }}
              >
                <Download aria-hidden="true" className="size-4" />
                {t("account.login.export")}
              </Button>
              <Button
                disabled={working}
                onClick={() => {
                  void act(() => signOut())
                }}
              >
                <LogOut aria-hidden="true" className="size-4" />
                {t("account.login.signOut")}
              </Button>
              <Button
                variant="danger"
                disabled={working}
                onClick={() => {
                  setActionError(undefined)
                  setDeleteText("")
                }}
              >
                <Trash2 aria-hidden="true" className="size-4" />
                {t("account.login.delete")}
              </Button>
            </div>
          </section>
          {actionError?.area === "account" && deleteText === null && (
            <Notice tone="danger" role="alert">
              {t(actionError.key)}
            </Notice>
          )}
          <Dialog
            open={deleteText !== null}
            onClose={closeDelete}
            title={t("account.login.delete")}
            variant="center"
            footer={
              <div className="flex flex-wrap gap-2">
                <Button
                  variant="danger"
                  disabled={working || deleteText !== ACCOUNT_DELETE_CONFIRMATION}
                  onClick={() => {
                    if (deleteText === ACCOUNT_DELETE_CONFIRMATION)
                      void act(() => signOut(deleteText))
                  }}
                >
                  {t("account.login.confirmDelete")}
                </Button>
                <Button disabled={working} onClick={closeDelete}>
                  {t("settings.resetCancel")}
                </Button>
              </div>
            }
          >
            {deleteText !== null && (
              <div className="flex flex-col gap-3">
                <p id={deleteHintId} className="text-14 text-text-2">
                  {t("account.login.deleteHint")}
                </p>
                <label className="flex flex-col gap-1 text-13 text-text-2">
                  {t("account.login.deleteInput", { confirmation: ACCOUNT_DELETE_CONFIRMATION })}
                  <input
                    autoComplete="off"
                    autoCapitalize="off"
                    spellCheck={false}
                    aria-describedby={deleteHintId}
                    className="h-11 min-w-0 rounded-button border border-border bg-surface-1 px-3 text-15 text-text-1"
                    disabled={working}
                    value={deleteText}
                    onChange={(event) => {
                      setDeleteText(event.target.value)
                    }}
                  />
                </label>
                {actionError?.area === "account" && (
                  <Notice tone="danger" role="alert">
                    {t(actionError.key)}
                  </Notice>
                )}
              </div>
            )}
          </Dialog>
        </>
      )}
    </div>
  )
}
