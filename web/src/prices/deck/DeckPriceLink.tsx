import { Coins } from "lucide-react"
import { Link } from "react-router"

import { useDeckPriceCopy } from "./copy"

/** The deck builder's way into the price page, carrying the deck's share code. */
export function DeckPriceLink({ code }: { readonly code: string }): React.ReactNode {
  const copy = useDeckPriceCopy()
  return (
    <Link
      to={"/decks/prices?d=" + encodeURIComponent(code)}
      className="inline-flex min-h-9 items-center gap-1.5 text-13 font-medium text-accent-text hover:underline"
    >
      <Coins aria-hidden="true" className="size-4" />
      {copy.open}
    </Link>
  )
}
