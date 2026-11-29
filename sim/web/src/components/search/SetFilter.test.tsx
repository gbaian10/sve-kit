import { screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useState } from "react"
import { expect, it } from "vitest"

import type { SearchOptions } from "../../data"
import type { NameSource } from "../../domain/nameDisplay"
import { formatQuery } from "../../domain/query/codec"
import { DEFAULT_QUERY } from "../../domain/query/model"
import { renderInRouter } from "../../test-utils"
import { SetFilter } from "./SetFilter"

const name = (text: string): NameSource => ({
  original: { lang: "ja", text },
  translations: { "zh-Hant": `譯名${text}`, en: `English ${text}` },
})

const sets = [
  { code: "booster-a", publicCode: "BX01", kind: "booster", name: name("補充甲") },
  { code: "booster-b", publicCode: "BX02", kind: "booster", name: name("補充乙") },
  { code: "collab-a", publicCode: "CX01", kind: "collaboration", name: name("合作甲") },
  { code: "collab-b", publicCode: "CX02", kind: "collaboration", name: name("合作乙") },
  { code: "special-pack", publicCode: "SP01", kind: "special_pack", name: name("特別卡包") },
  { code: "promo-a", publicCode: "PX01", kind: "promo", name: name("宣傳甲") },
  { code: "promo-b", publicCode: "PX02", kind: "promo", name: name("宣傳乙") },
  { code: "deck-csd", publicCode: "CSD02a", kind: "deck", name: name("牌組CSD") },
  { code: "deck-sd", publicCode: "SD01", kind: "deck", name: name("牌組SD") },
  { code: "deck-sdd", publicCode: "SDD01", kind: "deck", name: name("牌組SDD") },
  { code: "other-a", publicCode: "SX01", kind: "special", name: name("其他甲") },
  { code: "other-b", publicCode: "SX02", kind: "other", name: name("其他乙") },
]

const asSearchOption = (set: (typeof sets)[number] | undefined) => {
  if (!set) throw new Error("Missing synthetic set")
  return { ...set, id: set.code }
}

const quickSets: SearchOptions["quickSets"] = {
  recent: asSearchOption(sets[0]),
  promo: asSearchOption(sets[5]),
}

function Harness({
  items = sets,
  quick = quickSets,
  initial = [],
}: {
  readonly items?: typeof sets
  readonly quick?: SearchOptions["quickSets"]
  readonly initial?: string[]
}) {
  const [selected, setSelected] = useState(initial)
  return (
    <>
      <SetFilter
        sets={items}
        quickSets={quick}
        counts={Object.fromEntries(items.map((set) => [set.code, 1]))}
        textLang="zh-Hant"
        selected={selected}
        onChange={setSelected}
      />
      <output aria-label="url">
        {formatQuery({ ...DEFAULT_QUERY, sets: selected }).toString()}
      </output>
    </>
  )
}

async function openFilter(items = sets, quick = quickSets, initial: string[] = []) {
  await renderInRouter(<Harness items={items} quick={quick} initial={initial} />)
  const button = screen.getByRole("button", { name: /^卡包/u })
  await userEvent.click(button)
  return document.getElementById(button.getAttribute("aria-controls") ?? "")
}

it("groups by family kind and splits decks by their leading letter prefix", async () => {
  const dropdown = await openFilter()
  const lists = within(dropdown as HTMLElement).getAllByRole("list")
  expect(
    lists.map((list) =>
      within(list)
        .getAllByRole("checkbox")
        .map((checkbox) => checkbox.getAttribute("aria-label")),
    ),
  ).toEqual([
    ["BX01 譯名補充甲", "BX02 譯名補充乙"],
    ["CX01 譯名合作甲", "CX02 譯名合作乙"],
    ["SP01 譯名特別卡包"],
    ["PX01 譯名宣傳甲", "PX02 譯名宣傳乙"],
    ["CSD02a 譯名牌組CSD"],
    ["SD01 譯名牌組SD"],
    ["SDD01 譯名牌組SDD"],
    ["SX01 譯名其他甲"],
    ["SX02 譯名其他乙"],
  ])
  expect(within(dropdown as HTMLElement).getAllByRole("separator")).toHaveLength(2)
})

it("keeps quick buttons and dropdown selections in sync with the URL", async () => {
  await renderInRouter(<Harness />)
  const dropdownButton = screen.getByRole("button", { name: /^卡包/u })
  await userEvent.click(dropdownButton)
  const latest = screen.getByRole("button", { name: "最新卡包：譯名補充甲" })
  const promo = screen.getByRole("button", { name: "PX01 譯名宣傳甲" })
  await userEvent.click(latest)
  expect(latest).toHaveAttribute("aria-pressed", "true")
  expect(screen.getByLabelText("url")).toHaveTextContent(/^set=booster-a$/u)

  const dropdown = document.getElementById(dropdownButton.getAttribute("aria-controls") ?? "")
  const latestCheckbox = within(dropdown as HTMLElement).getByRole("checkbox", {
    name: "BX01 譯名補充甲",
  })
  expect(latestCheckbox).toBeChecked()
  await userEvent.click(
    within(dropdown as HTMLElement).getByRole("checkbox", { name: "PX01 譯名宣傳甲" }),
  )
  expect(promo).toHaveAttribute("aria-pressed", "true")
  expect(screen.getByLabelText("url")).toHaveTextContent(/^set=booster-a%2Cpromo-a$/u)
  await userEvent.click(latest)
  expect(latest).toHaveAttribute("aria-pressed", "false")
  expect(promo).toHaveAttribute("aria-pressed", "true")
})

it("hides quick buttons when no recent set or unique promo is available", async () => {
  const noQuickSets: SearchOptions["quickSets"] = {}
  await renderInRouter(<Harness quick={noQuickSets} />)
  expect(screen.queryByRole("button", { name: /最新/u })).not.toBeInTheDocument()
  expect(screen.queryByRole("button", { name: "PX01 譯名宣傳甲" })).not.toBeInTheDocument()
})

it("omits empty groups without leaving extra separators", async () => {
  const dropdown = await openFilter(
    sets.filter((set) => !["special_pack", "promo", "deck"].includes(set.kind)),
  )
  expect(within(dropdown as HTMLElement).getAllByRole("list")).toHaveLength(4)
  expect(within(dropdown as HTMLElement).queryAllByRole("separator")).toHaveLength(0)
})

it("replaces an unavailable set on select all, then allows exclusion and clearing", async () => {
  const dropdown = (await openFilter(sets, quickSets, ["old-pack"])) as HTMLElement
  const url = () => decodeURIComponent(screen.getByLabelText("url").textContent)
  const summary = () => screen.getByRole("button", { name: /^卡包/u }).textContent
  await userEvent.click(within(dropdown).getByRole("button", { name: "全選" }))
  expect(
    within(dropdown)
      .getAllByRole("checkbox")
      .every((box) => box.matches(":checked")),
  ).toBe(true)
  expect(url()).toBe(
    `set=${sets
      .map((set) => set.code)
      .sort()
      .join(",")}`,
  )
  expect(summary()).toContain("全部（已勾選 12 項）")

  await userEvent.click(within(dropdown).getByRole("checkbox", { name: "CX02 譯名合作乙" }))
  expect(url()).not.toContain("collab-b")
  expect(summary()).toContain("全部，除了 CX02 譯名合作乙")

  await userEvent.click(within(dropdown).getByRole("button", { name: "全選" }))
  await userEvent.click(within(dropdown).getByRole("button", { name: "全部取消" }))
  expect(url()).toBe("")
  expect(summary()).toContain("全部")
})

it("selects and clears only the sets the search matches", async () => {
  const dropdown = (await openFilter()) as HTMLElement
  const url = () => decodeURIComponent(screen.getByLabelText("url").textContent)
  await userEvent.click(within(dropdown).getByRole("checkbox", { name: "SD01 譯名牌組SD" }))
  await userEvent.type(within(dropdown).getByRole("searchbox"), "合作")
  await userEvent.click(within(dropdown).getByRole("button", { name: "全選符合項目" }))
  expect(url()).toBe("set=collab-a,collab-b,deck-sd")

  await userEvent.click(within(dropdown).getByRole("button", { name: "取消符合項目" }))
  expect(url()).toBe("set=deck-sd")
})

it("clears a set code from another edition when deselecting all", async () => {
  const items = sets.slice(0, 2)
  await renderInRouter(
    <Harness items={items} quick={{}} initial={["old-pack", ...items.map((set) => set.code)]} />,
  )
  await userEvent.click(screen.getByRole("button", { name: /^卡包/u }))
  await userEvent.click(screen.getByRole("button", { name: "全部取消" }))
  expect(screen.getByLabelText("url")).toBeEmptyDOMElement()
})

it("titles each kind section and selects or clears one section at a time", async () => {
  const dropdown = (await openFilter()) as HTMLElement
  const url = () => decodeURIComponent(screen.getByLabelText("url").textContent)
  const titles = ["補充包", "合作包", "特殊卡包", "PR", "牌組", "特別商品", "其他商品"]
  const checklist = within(within(dropdown).getByRole("group", { name: "卡包" }))
  expect(checklist.getAllByRole("group")).toEqual(
    titles.map((name) => checklist.getByRole("group", { name })),
  )
  const deck = () => within(dropdown).getByRole("checkbox", { name: "全選此區：牌組" })
  const booster = () => within(dropdown).getByRole("checkbox", { name: "全選此區：補充包" })
  await userEvent.click(within(dropdown).getByRole("checkbox", { name: "SD01 譯名牌組SD" }))
  expect(deck()).toBePartiallyChecked()
  expect((deck() as HTMLInputElement).indeterminate).toBe(true)
  await userEvent.click(deck())
  expect(deck()).toBeChecked()
  expect(deck()).not.toBePartiallyChecked()
  expect(url()).toBe("set=deck-csd,deck-sd,deck-sdd")
  expect(screen.getByRole("button", { name: /^卡包/u })).toHaveTextContent("牌組（全部）")

  await userEvent.type(within(dropdown).getByRole("searchbox"), "甲")
  expect(booster()).not.toBeChecked()
  await userEvent.click(booster())
  expect(url()).toBe("set=booster-a,deck-csd,deck-sd,deck-sdd")
  await userEvent.click(booster())
  await userEvent.clear(within(dropdown).getByRole("searchbox"))
  await userEvent.click(deck())
  expect(deck()).not.toBeChecked()
  expect(url()).toBe("")
})
