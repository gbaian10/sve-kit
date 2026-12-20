import { render } from "@testing-library/react"
import { expect, it } from "vitest"

import type { CardSummary } from "../../../data"
import { type BattleCards, BattleCardsContext, type KnownCard } from "../battle-cards"
import { LeaderAvatar } from "./Cards"

const card = { printing_id: "p:leader", face: 0 }
const known: KnownCard = {
  summary: { printingId: card.printing_id, faceId: "f:front" } as CardSummary,
  name: { text: "Leader", lang: "en" },
  original: undefined,
  untranslated: false,
  classLabel: null,
  wording: undefined,
}

function avatar(portrait?: KnownCard["portrait"]) {
  const cards: BattleCards = {
    find: () => ({ ...known, portrait }),
    images: {
      cardImage: (printing, face) => ({
        src: `/${printing}/${face}.webp`,
        width: 160,
        height: 224,
      }),
      asset: () => undefined,
    },
    text: undefined,
    search: () => [],
  }
  return (
    <BattleCardsContext value={cards}>
      <LeaderAvatar card={card} />
    </BattleCardsContext>
  )
}

it("positions the full card in the avatar and returns to the original crop for old snapshots", () => {
  const view = render(avatar({ left: 0.25, top: 0.125, width: 0.5, height: 0.25 }))
  const image = view.container.querySelector("img")
  expect(image).toHaveAttribute("src", "/p:leader/f:front.webp")
  expect(image).toHaveStyle({ left: "-50%", top: "-50%", width: "200%", height: "400%" })
  expect(view.container.querySelector(".bp-art-box")).toBeNull()
  view.rerender(avatar())
  expect(view.container.querySelector(".bp-art-box img")).toHaveAttribute(
    "src",
    "/p:leader/f:front.webp",
  )
  const style = view.container.querySelector<HTMLElement>(".bp-art")?.style
  expect(style?.getPropertyValue("--zoom")).toBe("1.35")
  expect(style?.getPropertyValue("--focus")).toBe("25%")
})
