import { isBuildEntryMissing } from "../data"

const RETRIED = "sve-kit:chunk-reloaded"

export async function reloadOnceForChunkError(
  entry: string,
  reload: () => void,
  isCurrentPage: () => boolean,
): Promise<void> {
  if (!navigator.onLine) return
  try {
    if (sessionStorage.getItem(RETRIED) === entry) return
    // A missing entry allows a later deployment to recover even after a previous retry.
    const retired = await isBuildEntryMissing(entry)
    const previous = sessionStorage.getItem(RETRIED)
    if (previous === entry || (previous !== null && !retired) || !isCurrentPage()) return
    sessionStorage.setItem(RETRIED, retired ? entry : "current")
  } catch {
    // If the network or storage is unavailable, let the import's original error surface.
    return
  }
  reload()
}
