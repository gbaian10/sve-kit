export async function isBuildEntryMissing(entry: string): Promise<boolean> {
  // The cached entry can outlive the deployment that served it.
  const response = await fetch(entry, {
    method: "HEAD",
    cache: "no-store",
    signal: AbortSignal.timeout(3000),
  })
  return response.status === 404
}
