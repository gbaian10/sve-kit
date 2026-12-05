import { parseEnv as parseDotEnv } from "node:util"

export function parseEnv(text: string): Map<string, string> {
  return new Map(
    Object.entries(parseDotEnv(text)).filter(
      (entry): entry is [string, string] => entry[1] !== undefined,
    ),
  )
}
