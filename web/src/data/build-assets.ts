export async function isBuildEntryMissing(entry: string): Promise<boolean> {
  // The cached entry can outlive the deployment that served it. A tab Chromium restored from its
  // HTTP cache answers even no-store requests for a cached URL from that cache, so the probe uses
  // a URL the cache cannot hold.
  const probe = new URL(entry)
  probe.searchParams.set("probe", `${String(Date.now())}-${String(Math.random()).slice(2)}`)
  const response = await fetch(probe, {
    method: "HEAD",
    cache: "no-store",
    signal: AbortSignal.timeout(3000),
  })
  return response.status === 404
}
