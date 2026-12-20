// case: import sorting -> simple-import-sort/imports
import { useState } from "react"
import { clsx } from "clsx"

// case: mixed exports defeat fast refresh -> react/only-export-components
export function helper() {
  return clsx("flex")
}

// case: hook order -> react-hooks/rules-of-hooks
export function Conditional({ ok }: { readonly ok: boolean }) {
  if (ok) useState(false)
  return <p>{helper()}</p>
}

// case: export sorting and two non-component exports -> simple-import-sort/exports, react/only-export-components, react/only-export-components
export { useState, clsx }
