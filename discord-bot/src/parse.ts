// `[[…]]` inline card references in a chat message. Pure text handling: the Gateway
// adapter decides which messages reach this (bots, allowed channels).

export interface ParseOptions {
  /** Queries answered per message; later ones are counted in `ignored`. */
  readonly limit?: number
  /** Longest query in code points; a longer bracket is not a card reference. */
  readonly maxLength?: number
}

export interface ParsedQueries {
  readonly queries: readonly string[]
  /** Distinct queries beyond `limit`, so the reply can say they were skipped. */
  readonly ignored: number
}

const DEFAULT_QUERY_LIMIT = 3
const DEFAULT_QUERY_LENGTH = 60

// Code never asks for a card: fenced blocks first, so their backticks do not pair up as inline code.
const CODE = /```[\s\S]*?(?:```|$)|``[^\n]*?``|`[^`\n]*`/gu
// A backslash before the brackets is Discord's own escape and stays literal text.
const REFERENCE = /(\\)?\[\[([^[\]\n]+)\]\]/gu

/** The card queries of one message, in order of appearance and without repeats. */
export function parseCardQueries(content: string, options: ParseOptions = {}): ParsedQueries {
  const limit = options.limit ?? DEFAULT_QUERY_LIMIT
  const maxLength = options.maxLength ?? DEFAULT_QUERY_LENGTH
  const seen = new Set<string>()
  const queries: string[] = []
  let ignored = 0
  for (const match of content.replace(CODE, " ").matchAll(REFERENCE)) {
    if (match[1] !== undefined) continue
    const query = (match[2] ?? "").trim().replaceAll(/\s+/gu, " ")
    if (query === "" || Array.from(query).length > maxLength) continue
    const key = query.normalize("NFKC").toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    if (queries.length < limit) queries.push(query)
    else ignored += 1
  }
  return { queries, ignored }
}
