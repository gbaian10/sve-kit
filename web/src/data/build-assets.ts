export async function isBuildEntryMissing(entry: string): Promise<boolean> {
  // A restored Chromium tab can reuse a cached entry even for a no-store request.
  const probe = new URL(entry)
  probe.searchParams.set("probe", crypto.randomUUID())
  const response = await fetch(probe, {
    method: "HEAD",
    cache: "no-store",
    signal: AbortSignal.timeout(3000),
  })
  return response.status === 404
}
