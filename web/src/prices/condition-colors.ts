const CONDITION_CLASSES: Readonly<Record<string, string>> = {
  a: "bg-condition-a text-condition-ink-dark",
  "a-": "bg-condition-a-minus text-condition-ink-dark",
  b: "bg-condition-b text-condition-ink-dark",
  c: "bg-condition-c text-condition-ink-dark",
  d: "bg-condition-d text-condition-ink",
}

export function conditionClass(condition: string): string {
  if (condition === "graded" || condition.startsWith("graded:"))
    return "bg-condition-graded text-condition-ink"
  const unknown = "bg-condition-unknown text-condition-ink"
  return Object.hasOwn(CONDITION_CLASSES, condition)
    ? (CONDITION_CLASSES[condition] ?? unknown)
    : unknown
}
