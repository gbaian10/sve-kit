export function postJson(
  url: string,
  body: Record<string, unknown>,
  headers?: Record<string, string>,
): Promise<Response> {
  // eslint-disable-next-line no-restricted-globals -- Upstream credentials are only available in the Worker.
  return fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...headers },
    body: JSON.stringify(body),
    // Workers reject redirect: "error"; with "manual" a 3xx is not ok and fails below.
    redirect: "manual",
    signal: AbortSignal.timeout(10_000),
  })
}

export async function post(
  url: string,
  body: Record<string, unknown>,
  headers?: Record<string, string>,
): Promise<unknown> {
  const response = await postJson(url, body, headers)
  if (!response.ok) throw new Error("Upstream request failed")
  return response.json()
}

export function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null
    ? (value as Record<string, unknown>)[name]
    : undefined
}
