// `[[…]]` inline card references in a chat message. Pure text handling: the Gateway
// adapter decides which messages reach this (bots, allowed channels).

export interface ParsedQueries {
  readonly queries: readonly string[]
  /** Distinct queries beyond the limit, so the reply can say they were skipped. */
  readonly ignored: number
}

const QUERY_LIMIT = 3
const MAX_QUERY_LENGTH = 60

// Code never asks for a card: fenced blocks first, so their backticks do not pair up as inline code.
const CODE = /```[\s\S]*?(?:```|$)|``[^\n]*?``|`[^`\n]*`/gu
// A backslash before the brackets is Discord's own escape and stays literal text.
const REFERENCE = /(\\)?\[\[([^[\]\n]+)\]\]/gu

/** The card queries of one message, in order of appearance and without repeats. */
export function parseCardQueries(content: string): ParsedQueries {
  const seen = new Set<string>()
  const queries: string[] = []
  let ignored = 0
  for (const match of content.replace(CODE, " ").matchAll(REFERENCE)) {
    if (match[1] !== undefined) continue
    const query = (match[2] ?? "").trim().replaceAll(/\s+/gu, " ")
    if (query === "" || Array.from(query).length > MAX_QUERY_LENGTH) continue
    const key = query.normalize("NFKC").toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    if (queries.length < QUERY_LIMIT) queries.push(query)
    else ignored += 1
  }
  return { queries, ignored }
}
