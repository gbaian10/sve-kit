import { isBuildEntryMissing } from "../data"

const RETRIED = "sve-kit:chunk-reloaded"

export interface ChunkErrorRecovery {
  /** Reload the page to pick up the current deployment. */
  readonly reload: boolean
  /** Report the error: it is not a deployment the reload recovers from. */
  readonly report: boolean
}

const LEAVE: ChunkErrorRecovery = { reload: false, report: true }

export async function recoverFromChunkError(
  entry: string,
  isCurrentPage: () => boolean,
): Promise<ChunkErrorRecovery> {
  if (!navigator.onLine) return LEAVE
  let retired: boolean
  try {
    // The reload this page came from did not help; another one would loop.
    if (sessionStorage.getItem(RETRIED) === entry) return LEAVE
    // A missing entry allows a later deployment to recover even after a previous retry.
    retired = await isBuildEntryMissing(entry)
    const previous = sessionStorage.getItem(RETRIED)
    if (previous === entry || (previous !== null && !retired)) return LEAVE
    if (!isCurrentPage()) return { reload: false, report: !retired }
    sessionStorage.setItem(RETRIED, retired ? entry : "current")
  } catch {
    // If the network or storage is unavailable, let the import's original error surface.
    return LEAVE
  }
  return { reload: true, report: !retired }
}
