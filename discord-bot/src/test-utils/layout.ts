import {
  type ActionRow,
  type Button,
  componentsOf,
  type Container,
  type ContainerChild,
  type Reply,
  type StringSelect,
} from "../reply/message"

// Readers over a Components V2 reply, so a test names what it looks at (the heading, the
// footer, a row) instead of the position of a component.

export const boxOf = (reply: Reply): Container | undefined =>
  reply.components.find((item) => item.type === 17)

/** The component types inside the box, in order: the layout at a glance. */
export const shapeOf = (reply: Reply): number[] =>
  (boxOf(reply)?.components ?? []).map((item) => item.type)

/** The component types at the top of the message, in order. */
export const topOf = (reply: Reply): number[] => reply.components.map((item) => item.type)

export const textsOf = (reply: Reply): string[] =>
  componentsOf(reply).flatMap((item) => (item.type === 10 ? [item.content] : []))

/** The card name of the heading, without the class icon before it. */
export const titleOf = (reply: Reply): string | undefined =>
  textsOf(reply)
    .find((content) => content.startsWith("## "))
    ?.split("\n")[0]
    ?.replace(/^## (?:<:\w+:\d+> )?/u, "")

/** Text above the box ("maybe you meant"), or the whole of a reply that is one line of text. */
export const noteOf = (reply: Reply): string | undefined => {
  const [first] = reply.components
  return first?.type === 10 ? first.content : undefined
}

/** Every row of controls in the order shown: those inside a box and those at the top. */
export const rowsOf = (reply: Reply): ActionRow[] =>
  reply.components
    .flatMap((item): (ContainerChild | ActionRow)[] =>
      item.type === 17 ? item.components : [item],
    )
    .filter((item) => item.type === 1)

/** The row under the box of a card: what is about the reply as a whole. */
export const outsideOf = (reply: Reply): ActionRow | undefined =>
  reply.components.find((item) => item.type === 1)

export const buttonsOf = (reply: Reply): Button[] =>
  rowsOf(reply)
    .flatMap((row) => row.components)
    .filter((item) => item.type === 2)

export const selectsOf = (reply: Reply): StringSelect[] =>
  rowsOf(reply)
    .flatMap((row) => row.components)
    .filter((item) => item.type === 3)

const isControl = (item: ContainerChild) => item.type === 1

/** The card's own part of the box: everything above the rule that starts the controls. */
const cardPartOf = (reply: Reply): ContainerChild[] => {
  const children = boxOf(reply)?.components ?? []
  const first = children.findIndex(isControl)
  return first === -1 ? children : children.slice(0, first - 1)
}

/** The small print under the card text, without its markdown. */
export const footerOf = (reply: Reply): string => {
  const last = cardPartOf(reply).at(-1)
  return last?.type === 10 ? last.content.replace(/^-# /u, "") : ""
}

/** The parts of the card text: the texts between the first rule and the footer. */
export const effectOf = (reply: Reply): string[] => {
  const part = cardPartOf(reply)
  return part
    .slice(part.findIndex((item) => item.type === 14) + 1, -1)
    .flatMap((item) => (item.type === 10 ? [item.content] : []))
}

/**
 * What Discord would refuse in a Components V2 message, as far as its documented counts and
 * lengths tell without sending it. Empty for a message it takes.
 */
export const refusalsOf = (reply: Pick<Reply, "components">): string[] => {
  const parts = componentsOf(reply)
  const found: string[] = []
  const ids = new Set<string>()
  const id = (value: string | undefined) => {
    if (value === undefined) return
    if (value.length > 100) found.push("a custom_id over 100 characters")
    if (ids.has(value)) found.push("a custom_id used twice")
    ids.add(value)
  }
  let text = 0
  for (const part of parts) {
    if (part.type === 10) {
      text += part.content.length
      if (part.content === "") found.push("an empty text")
    } else if (part.type === 2) {
      if (part.url !== undefined && part.url.length > 512)
        found.push("a button URL over 512 characters")
      if (part.label === "" || part.label.length > 80) found.push("a button label of 0 or over 80")
      id(part.custom_id)
    } else if (part.type === 3) {
      if (part.options.length === 0 || part.options.length > 25)
        found.push("a select of 0 or over 25 options")
      for (const option of part.options)
        if (option.label === "" || option.label.length > 100 || option.value === "")
          found.push("an option label of 0 or over 100, or without a value")
      id(part.custom_id)
    } else if (part.type === 1 && (part.components.length === 0 || part.components.length > 5))
      found.push("a row of 0 or over 5")
  }
  if (parts.length > 40) found.push("over 40 components")
  if (text > 4000) found.push("over 4,000 characters of text")
  return found
}
