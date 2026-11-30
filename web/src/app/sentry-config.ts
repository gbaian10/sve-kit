export function sentrySampleRate(
  deploy: "local" | "dev" | "prod",
  configured?: string,
  onInvalid: "reject" | "useDefault" = "reject",
): number {
  if (deploy === "local") return 0
  if (deploy === "dev") return 1
  const rate = Number(configured || "0.2")
  if (Number.isFinite(rate) && rate >= 0 && rate <= 1) return rate
  if (onInvalid === "useDefault") return 0.2
  throw new Error("SVE_SENTRY_PROD_SAMPLE_RATE must be a number from 0 to 1")
}
