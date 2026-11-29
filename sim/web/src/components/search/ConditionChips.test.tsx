import { screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useState } from "react"
import { describe, expect, it } from "vitest"

import { formatQuery, parseQuery } from "../../domain/query/codec"
import { DEFAULT_QUERY, type QueryState } from "../../domain/query/model"
import { renderInRouter } from "../../test-utils"
import { ConditionChips } from "./ConditionChips"
import type { SelectionGroup } from "./selection-summary"

const GROUPS = {
  pr: ["pr:br", "pr:gr", "pr:unknown"],
  token: ["token:follower", "token:spell"],
  leader: ["leader:gold", "leader:white"],
}

function Harness({
  initial,
  sets = [],
}: {
  readonly initial: string
  readonly sets?: readonly SelectionGroup[]
}) {
  const [query, setQuery] = useState<QueryState>(() => parseQuery(new URLSearchParams(initial)))
  return (
    <>
      <ConditionChips
        query={query}
        edition="jp"
        classLabel={(code) => code}
        rarityLabel={(code) => code.toUpperCase()}
        typeLabel={(code) => ({ spell: "法術", follower: "從者" })[code] ?? code}
        traitLabel={(code) => ({ pixie: "妖精" })[code] ?? code}
        artistLabel={(id) => ({ "y:a": "Hisakata" })[id] ?? id}
        setLabel={(code) => code}
        setSections={sets}
        keywordLabel={(id) => id}
        groups={GROUPS}
        onChange={setQuery}
        onClear={() => {
          setQuery(DEFAULT_QUERY)
        }}
      />
      <output aria-label="url">{formatQuery(query).toString()}</output>
    </>
  )
}

const chips = () =>
  within(screen.getByRole("group", { name: "目前條件" }))
    .getAllByRole("button", { name: /^移除條件：/u })
    .map((button) => button.getAttribute("aria-label")?.replace(/^移除條件：/u, ""))
const url = () => decodeURIComponent(screen.getByLabelText("url").textContent)

describe("condition chips for grouped values", () => {
  it("round trips premium in the URL and removes its applied condition chip", async () => {
    await renderInRouter(<Harness initial="rarity=sr,premium" />)
    expect(chips()).toEqual(["SR", "Premium（碎閃）"])
    expect(url()).toBe("rarity=premium,sr")
    await userEvent.click(screen.getByRole("button", { name: "移除條件：Premium（碎閃）" }))
    expect(chips()).toEqual(["SR"])
    expect(url()).toBe("rarity=sr")
  })

  it("clears premium when clearing all applied conditions", async () => {
    await renderInRouter(<Harness initial="rarity=premium" />)
    expect(chips()).toEqual(["Premium（碎閃）"])
    await userEvent.click(screen.getByRole("button", { name: "清除" }))
    expect(url()).toBe("")
    expect(screen.queryByRole("group", { name: "目前條件" })).not.toBeInTheDocument()
  })

  it("shows one chip for a complete set of sub-values and clears the whole group from it", async () => {
    await renderInRouter(
      <Harness initial="type=leader:gold,leader:white&rarity=pr:br,pr:gr,pr:unknown" />,
    )
    expect(chips()).toEqual(["PR", "主戰者"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：主戰者" }))
    expect(chips()).toEqual(["PR"])
    expect(url()).toBe("rarity=pr:br,pr:gr,pr:unknown")
    await userEvent.click(screen.getByRole("button", { name: "移除條件：PR" }))
    expect(screen.queryByRole("group", { name: "目前條件" })).not.toBeInTheDocument()
    expect(url()).toBe("")
  })

  it("shows one chip when the parent and sub-values coexist, and its × clears both", async () => {
    await renderInRouter(<Harness initial="rarity=pr,pr:gr,br&type=token,token:spell,follower" />)
    expect(chips()).toEqual(["BR", "PR", "從者", "Token"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：Token" }))
    expect(chips()).toEqual(["BR", "PR", "從者"])
    expect(url()).toBe("type=follower&rarity=br,pr,pr:gr")
    await userEvent.click(screen.getByRole("button", { name: "移除條件：PR" }))
    expect(url()).toBe("type=follower&rarity=br")
  })

  it("keeps one chip per sub-value while the selection is partial, each removable alone", async () => {
    await renderInRouter(<Harness initial="type=leader:gold,token:spell&rarity=pr:gr" />)
    expect(chips()).toEqual(["PR（GR）", "Token・法術", "主戰者・金框"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：Token・法術" }))
    expect(chips()).toEqual(["PR（GR）", "主戰者・金框"])
    // Location tokens read from an older `type=` URL are written back as `loc=`.
    expect(url()).toBe("loc=leader:gold&rarity=pr:gr")
    await userEvent.click(screen.getByRole("button", { name: "移除條件：PR（GR）" }))
    expect(url()).toBe("loc=leader:gold")
  })

  it("lists deck locations after types and traits after them, each removable alone", async () => {
    await renderInRouter(<Harness initial="type=spell&loc=main,evolve&trait=pixie,unknown" />)
    expect(chips()).toEqual(["法術", "主牌組", "進化", "妖精", "unknown"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：主牌組" }))
    expect(url()).toBe("type=spell&loc=evolve&trait=pixie,unknown")
    await userEvent.click(screen.getByRole("button", { name: "移除條件：妖精" }))
    expect(url()).toBe("type=spell&loc=evolve&trait=unknown")
    expect(chips()).toEqual(["法術", "進化", "unknown"])
  })

  it("shows one removable chip per artist, in the order the panel lists them", async () => {
    await renderInRouter(<Harness initial="trait=pixie&artist=y:b,y:a" />)
    expect(chips()).toEqual(["妖精", "Hisakata", "y:b"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：Hisakata" }))
    expect(url()).toBe("trait=pixie&artist=y:b")
  })
})

it("removes each printing mark independently and clears both with all conditions", async () => {
  await renderInRouter(<Harness initial="stamp=1&serial=1&errata=1" />)
  expect(chips()).toEqual(["標誌卡", "編號卡", "只顯示勘誤卡"])
  await userEvent.click(screen.getByRole("button", { name: "移除條件：標誌卡" }))
  expect(url()).toBe("serial=1&errata=1")
  await userEvent.click(screen.getByRole("button", { name: "移除條件：編號卡" }))
  expect(url()).toBe("errata=1")
  await userEvent.click(screen.getByRole("button", { name: "清除" }))
  expect(url()).toBe("")
})

it("ignores the removed PR condition and keeps remaining chips removable", async () => {
  await renderInRouter(<Harness initial="pr=1&stamp=1&sve=1" />)
  expect(chips()).toEqual(["標誌卡", "SVE 專屬"])
  await userEvent.click(screen.getByRole("button", { name: "移除條件：SVE 專屬" }))
  expect(chips()).toEqual(["標誌卡"])
  expect(url()).toBe("stamp=1")
})

describe("condition chips for sets", () => {
  const codes = ["bp01", "bp02", "bp03", "bp04", "bp05"]
  const sets = [{ key: "booster", title: "補充包", codes }]

  it("reads every set as one chip that clears back to all", async () => {
    await renderInRouter(<Harness initial={`set=${codes.join(",")}`} sets={sets} />)
    expect(chips()).toEqual(["卡包：全部（已勾選 5 項）"])
    await userEvent.click(
      screen.getByRole("button", { name: "移除條件：卡包：全部（已勾選 5 項）" }),
    )
    expect(url()).toBe("")
  })

  it("names the few sets left out", async () => {
    await renderInRouter(<Harness initial="set=bp01,bp02,bp04,bp05" sets={sets} />)
    expect(chips()).toEqual(["卡包：全部，除了 bp03"])
  })

  it("keeps an unavailable set removable and lists exactly half set by set", async () => {
    await renderInRouter(
      <Harness
        initial="set=bp01,bp02,old-pack"
        sets={[{ key: "booster", title: "補充包", codes: codes.slice(0, 4) }]}
      />,
    )
    expect(chips()).toEqual(["bp01", "bp02", "old-pack"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：old-pack" }))
    expect(chips()).toEqual(["bp01", "bp02"])
    expect(url()).toBe("set=bp01,bp02")
  })

  it("reads a whole section as one chip that clears only that section", async () => {
    const sections = [
      { key: "booster", title: "補充包", codes: ["bp01", "bp02"] },
      { key: "collaboration", title: "合作包", codes: ["cp01", "cp02", "cp03"] },
      { key: "deck", title: "牌組", codes: ["sd01", "sd02", "sd03", "sd04"] },
    ]
    await renderInRouter(
      <Harness initial="set=cp01,group:deck,sd01,sd02,sd03,sd04" sets={sections} />,
    )
    expect(chips()).toEqual(["cp01", "group:deck", "牌組（全部）"])
    await userEvent.click(screen.getByRole("button", { name: "移除條件：牌組（全部）" }))
    expect(url()).toBe("set=cp01,group:deck")
  })
})
