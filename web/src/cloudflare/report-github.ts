import {
  CARD_REPORT_REPOSITORY,
  type CardReportInput,
  type CardReportMetadata,
} from "../domain/card-report"
import { officialCardUrl } from "../domain/cardRoute"
import { field, post, postJson } from "./report-http"

export interface ReportGitHubEnv {
  readonly REPORT_GITHUB_APP_ID?: string
  readonly REPORT_GITHUB_INSTALLATION_ID?: string
  readonly REPORT_GITHUB_PRIVATE_KEY?: string
}

export class IssueRejected extends Error {}

const GITHUB = "https://api.github.com"
const GITHUB_HEADERS = {
  Accept: "application/vnd.github+json",
  "User-Agent": "sve-kit-card-report",
  "X-GitHub-Api-Version": "2022-11-28",
}
const encoder = new TextEncoder()

function base64Url(binary: string): string {
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/u, "")
}

async function signAppJwt(appId: string, privateKey: string): Promise<string> {
  const algorithm = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }
  const pem = privateKey.replaceAll(
    /-----BEGIN PRIVATE KEY-----|-----END PRIVATE KEY-----|\s/gu,
    "",
  )
  const key = await crypto.subtle.importKey(
    "pkcs8",
    Uint8Array.from(atob(pem), (char) => char.charCodeAt(0)),
    algorithm,
    false,
    ["sign"],
  )
  const now = Math.floor(Date.now() / 1000)
  const unsigned = [
    base64Url(JSON.stringify({ alg: "RS256", typ: "JWT" })),
    base64Url(JSON.stringify({ iat: now - 60, exp: now + 300, iss: appId })),
  ].join(".")
  const signature = await crypto.subtle.sign(algorithm, key, encoder.encode(unsigned))
  return `${unsigned}.${base64Url(String.fromCharCode(...new Uint8Array(signature)))}`
}

function neutralizeMentions(text: string): string {
  return text.replaceAll(/(?<![\p{L}\p{N}._%+-])@/gu, "@\u200b")
}

function plainTextMarkdown(text: string): string {
  // Indent every physical line so user Markdown cannot escape the literal block.
  return neutralizeMentions(text)
    .split(/\r\n|[\r\n]/u)
    .map((line) => `    ${line}`)
    .join("\n")
}

export async function reportInstallationToken(env: ReportGitHubEnv): Promise<string | null> {
  const appId = env.REPORT_GITHUB_APP_ID
  const installationId = env.REPORT_GITHUB_INSTALLATION_ID
  const privateKey = env.REPORT_GITHUB_PRIVATE_KEY
  if (
    !appId ||
    !/^[0-9]+$/u.test(appId) ||
    !installationId ||
    !/^[0-9]+$/u.test(installationId) ||
    !privateKey?.trim()
  )
    return null
  const jwt = await signAppJwt(appId, privateKey)
  const installation = await post(
    `${GITHUB}/app/installations/${installationId}/access_tokens`,
    { repositories: [CARD_REPORT_REPOSITORY.split("/")[1]], permissions: { issues: "write" } },
    { ...GITHUB_HEADERS, Authorization: `Bearer ${jwt}` },
  )
  const accessToken = field(installation, "token")
  if (typeof accessToken !== "string" || !accessToken) throw new Error("Missing installation token")
  return accessToken
}

export async function createIssue(
  report: CardReportMetadata & Pick<CardReportInput, "type" | "description">,
  title: string,
  reportKey: string,
  accessToken: string,
): Promise<number> {
  const body = [
    `- Card number: ${report.cardNo ?? "—"}`,
    ...(report.printingIntId === null ? [] : [`- Printing ID: ${String(report.printingIntId)}`]),
    `- Edition: ${report.edition.toUpperCase()}`,
    `- Interface language: ${report.uiLanguage}`,
    `- Data version: ${report.dataVersion}`,
    `- Issue type: ${report.type}`,
    ...(report.cardNo === null
      ? []
      : [`- Official card page: ${officialCardUrl(report.edition, report.cardNo)}`]),
    "",
    "### Description",
    "",
    plainTextMarkdown(report.description),
    "",
    `<!-- card-report:${reportKey} -->`,
  ].join("\n")
  const response = await postJson(
    `${GITHUB}/repos/${CARD_REPORT_REPOSITORY}/issues`,
    {
      title: neutralizeMentions(title),
      body,
      labels: ["card-report"],
    },
    { ...GITHUB_HEADERS, Authorization: `Bearer ${accessToken}` },
  )
  // A 4xx confirms GitHub rejected the request. A timeout or 5xx can follow a created issue.
  if (response.status >= 400 && response.status < 500) throw new IssueRejected()
  if (!response.ok) throw new Error("Issue creation result is unknown")
  const number = field(await response.json(), "number")
  if (typeof number !== "number" || !Number.isSafeInteger(number) || number <= 0)
    throw new Error("Missing issue number")
  return number
}
