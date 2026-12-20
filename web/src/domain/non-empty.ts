// Empty strings mean "missing" here. Whitespace and "0" are still values.
export function nonEmpty(value: string | null | undefined) {
  return value === "" ? undefined : value
}
