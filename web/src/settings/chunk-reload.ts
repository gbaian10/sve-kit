const RETRIED = "sve:chunk-reloaded"

export function reloadOnceForChunkError(reload: () => void): void {
  try {
    if (sessionStorage.getItem(RETRIED) !== null) return
    sessionStorage.setItem(RETRIED, "1")
  } catch {
    // A reload without a persistent marker could loop if the chunk is still unavailable.
    return
  }
  reload()
}
