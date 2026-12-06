// Condition grades as colour classes; the colours are tokens (src/styles), the same palette the
// Discord bot's condition badges use.
const CONDITION_CLASSES: Readonly<Record<string, string>> = {
  a: "bg-condition-a",
  "a-": "bg-condition-a-minus",
  b: "bg-condition-b",
  c: "bg-condition-c",
  d: "bg-condition-d",
}

/** The background class of a grade; graded copies share one, anything else is "unknown". */
export function conditionClass(condition: string): string {
  if (condition.startsWith("graded:")) return "bg-condition-graded"
  return Object.hasOwn(CONDITION_CLASSES, condition)
    ? (CONDITION_CLASSES[condition] ?? "bg-condition-unknown")
    : "bg-condition-unknown"
}
