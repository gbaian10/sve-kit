// case: literal console.log -> no-console
export function debug() {
  console.log("debug")
}

// case: console.warn is allowed -> none
export function warn() {
  console.warn("warn")
}

// case: unused import is reported once -> @typescript-eslint/no-unused-vars, import/no-duplicates
import { useState } from "react"

// case: unused variable is reported once -> @typescript-eslint/no-unused-vars
export function unusedVariable() {
  const leftover = 1
}

// case: an underscore exempts locals but not unused imports -> unused-imports/no-unused-imports, import/no-duplicates
import { useEffect as _effect } from "react"

export function withPlaceholder(_arg: string) {
  const _reserved = 1
}
