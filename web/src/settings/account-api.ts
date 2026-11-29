import { type AccountSession, fetchAccountSession } from "../data"

const MARKER = "sve-kit-cloud-session"
const guest: AccountSession = { account: null, providers: [] }
let session: Promise<AccountSession> | undefined

export function hadCloudSession(): boolean {
  try {
    return localStorage.getItem(MARKER) === "1"
  } catch {
    return false
  }
}

function rememberSession(signedIn: boolean) {
  try {
    if (signedIn) localStorage.setItem(MARKER, "1")
    else localStorage.removeItem(MARKER)
  } catch {
    // Account data still works without a local session hint.
  }
}

async function readSession(): Promise<AccountSession> {
  if (window.location.protocol !== "https:") return guest
  const value = (await fetchAccountSession()) ?? guest
  rememberSession(value.account !== null)
  return value
}

export function accountSession(refresh = false): Promise<AccountSession> {
  if (refresh || session === undefined) {
    const current = readSession()
    session = current
    void current.catch(() => {
      if (session === current) session = undefined
    })
  }
  return session
}

export function forgetAccount() {
  rememberSession(false)
}
