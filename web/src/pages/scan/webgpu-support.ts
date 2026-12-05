// Whether this browser can hand out a WebGPU adapter, asked once per page load and only when a
// scanner page opens, so moving between those pages does not re-check.

let pending: Promise<boolean> | undefined
let known: boolean | undefined

async function detect(): Promise<boolean> {
  try {
    if (!("gpu" in navigator)) return false
    return (await navigator.gpu.requestAdapter()) !== null
  } catch {
    return false
  }
}

export function scanWebGpuSupport(): Promise<boolean> {
  pending ??= detect().then((supported) => {
    known = supported
    return supported
  })
  return pending
}

/** The answer if a check has already finished, so a page can render it without waiting. */
export function knownScanWebGpuSupport(): boolean | undefined {
  return known
}

/** @internal For tests that change `navigator.gpu` between page loads. */
export function resetScanWebGpuSupport(): void {
  pending = undefined
  known = undefined
}
