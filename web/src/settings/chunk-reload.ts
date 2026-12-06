import { isBuildEntryMissing } from "../data"

const RETRIED = "sve-kit:chunk-reloaded"

type ChunkErrorRecovery = "reload-retired" | "reload-current" | "entry-already-retried" | "report"

function retriedEntries(): string[] {
  const stored = sessionStorage.getItem(RETRIED)
  if (stored === null) return []
  // Older builds stored a single entry URL or the marker "current".
  if (!stored.startsWith("[")) return [stored]
  const entries: unknown = JSON.parse(stored)
  if (!Array.isArray(entries) || !entries.every((entry) => typeof entry === "string")) {
    throw new Error("Invalid chunk reload history")
  }
  return entries
}

export async function recoverFromChunkError(
  entry: string,
  isCurrentPage: () => boolean,
): Promise<ChunkErrorRecovery> {
  if (!navigator.onLine || !isCurrentPage()) return "report"
  let retired: boolean
  try {
    // The reload this page came from did not help; another one would loop.
    if (retriedEntries().includes(entry)) return "entry-already-retried"
    // A missing entry allows a later deployment to recover even after a previous retry.
    retired = await isBuildEntryMissing(entry)
    const previous = retriedEntries()
    if (!isCurrentPage()) return "report"
    if (previous.includes(entry)) return "entry-already-retried"
    if (previous.length > 0 && !retired) return "report"
    sessionStorage.setItem(RETRIED, JSON.stringify([...previous, retired ? entry : "current"]))
  } catch {
    // If the network or storage is unavailable, let the import's original error surface.
    return "report"
  }
  return retired ? "reload-retired" : "reload-current"
}
