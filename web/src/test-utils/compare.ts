// Keep the default UTF-16 order even for numeric fixture values (10 precedes 6).
export function compareAsStrings(a: unknown, b: unknown): number {
  const left = String(a)
  const right = String(b)
  return left < right ? -1 : left > right ? 1 : 0
}
