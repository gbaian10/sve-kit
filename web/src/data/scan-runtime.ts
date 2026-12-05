// Build-time pins tie CDN binaries to the installed JavaScript package; see vite.config.ts.

export interface ScanRuntimeBinary {
  /** File name in onnxruntime-web's dist folder; also the last path segment on the CDN. */
  readonly file: string
  readonly bytes: number
  readonly sha256: string
  /** Tried in order; the next one is used only when a download cannot be made at all. */
  readonly urls: readonly string[]
}

type RuntimePin = Omit<ScanRuntimeBinary, "urls"> & { readonly version: string }

const CDNS = [
  (version: string, file: string) =>
    `https://cdn.jsdelivr.net/npm/onnxruntime-web@${version}/dist/${file}`,
  (version: string, file: string) => `https://unpkg.com/onnxruntime-web@${version}/dist/${file}`,
]

export function scanRuntimeBinary(
  pin: string = import.meta.env.SVE_SCAN_RUNTIME_PIN,
): ScanRuntimeBinary {
  const { version, ...binary } = JSON.parse(pin) as RuntimePin
  return { ...binary, urls: CDNS.map((url) => url(version, binary.file)) }
}
