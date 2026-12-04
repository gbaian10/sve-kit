import { createRemoteJWKSet, type JWTPayload, jwtVerify } from "jose"

interface AccessClaims extends JWTPayload {
  email?: string
}

const TEAM_ORIGIN = /^https:\/\/[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.cloudflareaccess\.com$/
let keySet: { issuer: string; resolve: ReturnType<typeof createRemoteJWKSet> } | undefined

export async function verifyAccess(
  request: Request,
  issuer: string | undefined,
  expectedAudience: string | undefined,
): Promise<AccessClaims | null> {
  const token = request.headers.get("Cf-Access-Jwt-Assertion")
  const audience = expectedAudience?.trim()
  if (!token || !issuer || !TEAM_ORIGIN.test(issuer) || !audience) return null

  try {
    if (keySet?.issuer !== issuer) {
      keySet = {
        issuer,
        resolve: createRemoteJWKSet(new URL("/cdn-cgi/access/certs", issuer)),
      }
    }
    const { payload } = await jwtVerify(token, keySet.resolve, {
      algorithms: ["RS256"],
      issuer,
      audience,
      requiredClaims: ["exp"],
    })
    const email = payload["email"]
    if (email !== undefined && typeof email !== "string") return null
    return payload
  } catch {
    return null
  }
}
