import { createRemoteJWKSet, jwtVerify } from "jose"

export interface AccessEnv {
  ACCESS_TEAM_DOMAIN?: string
  ACCESS_AUD?: string
}

const TEAM_ORIGIN = /^https:\/\/[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.cloudflareaccess\.com$/
let keySet: { issuer: string; resolve: ReturnType<typeof createRemoteJWKSet> } | undefined

export async function verifyAccess(request: Request, env: AccessEnv): Promise<boolean> {
  const token = request.headers.get("Cf-Access-Jwt-Assertion")
  const issuer = env.ACCESS_TEAM_DOMAIN
  const audience = env.ACCESS_AUD?.trim()
  if (!token || !issuer || !TEAM_ORIGIN.test(issuer) || !audience) return false

  try {
    if (keySet?.issuer !== issuer) {
      keySet = {
        issuer,
        resolve: createRemoteJWKSet(new URL("/cdn-cgi/access/certs", issuer)),
      }
    }
    await jwtVerify(token, keySet.resolve, {
      algorithms: ["RS256"],
      issuer,
      audience,
      requiredClaims: ["exp"],
    })
    return true
  } catch {
    return false
  }
}
