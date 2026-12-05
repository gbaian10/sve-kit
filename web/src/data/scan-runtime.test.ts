import { expect, it } from "vitest"

import { scanRuntimeBinary } from "./scan-runtime"

const pin = JSON.stringify({
  version: "1.31.1",
  file: "ort-wasm-simd-threaded.asyncify.wasm",
  bytes: 28747738,
  sha256: "b".repeat(64),
})

it("uses the pinned WebGPU binary with jsDelivr first and unpkg second", () => {
  expect(scanRuntimeBinary(pin)).toEqual({
    file: "ort-wasm-simd-threaded.asyncify.wasm",
    bytes: 28747738,
    sha256: "b".repeat(64),
    urls: [
      "https://cdn.jsdelivr.net/npm/onnxruntime-web@1.31.1/dist/ort-wasm-simd-threaded.asyncify.wasm",
      "https://unpkg.com/onnxruntime-web@1.31.1/dist/ort-wasm-simd-threaded.asyncify.wasm",
    ],
  })
})
