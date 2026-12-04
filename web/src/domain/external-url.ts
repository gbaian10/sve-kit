export function externalHttpsUrl(raw: string | null | undefined): string | undefined {
  if (raw === null || raw === undefined) return undefined
  const authority = /^https:\/\/([^/?#]+)/u.exec(raw)?.[1]
  if (authority === undefined || authority.includes("@") || /[\s\\\p{Cc}]/u.test(raw))
    return undefined
  return URL.canParse(raw) ? raw : undefined
}
