import { type ClassValue, clsx } from "clsx"

/** Keep this name in sync with the Tailwind selectors in the lint and formatter settings. */
export function cn(...classes: ClassValue[]): string {
  return clsx(classes)
}
