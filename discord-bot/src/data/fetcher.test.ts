import { createHash } from "node:crypto"
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

import { afterEach, beforeEach, describe, expect, it } from "bun:test"

import type { Fetcher } from "../../../web/src/data/cdn"
import { directoryFetcher, diskCachedFetcher } from "./fetcher"

const BASE = "https://export.invalid/root"
let directory: string

beforeEach(async () => {
  directory = await mkdtemp(path.join(tmpdir(), "svekit-bot-"))
})
afterEach(async () => {
  await rm(directory, { recursive: true, force: true })
})

const text = async (response: Response) => new TextDecoder().decode(await response.arrayBuffer())
const hashOf = (body: string) => createHash("sha256").update(body).digest("hex")

describe("export root fetcher", () => {
  it("serves files under the root and nothing else", async () => {
    await mkdir(path.join(directory, "root/snapshots"), { recursive: true })
    await writeFile(path.join(directory, "root/snapshots/a.json"), "inside")
    await writeFile(path.join(directory, "secret.txt"), "outside")
    const fetcher = directoryFetcher(BASE, path.join(directory, "root"))
    expect(await text(await fetcher(`${BASE}/snapshots/a.json`))).toBe("inside")
    expect(await text(await fetcher(`${BASE}/snapshots/a.json?v=3`))).toBe("inside")
    for (const url of [
      `${BASE}/snapshots/missing.json`,
      `${BASE}/../secret.txt`,
      `${BASE}/snapshots/%2e%2e/%2e%2e/secret.txt`,
      `${BASE}/%E0%A4%A`,
      `${BASE}/`,
      "https://elsewhere.invalid/snapshots/a.json",
    ])
      expect((await fetcher(url)).status).toBe(404)
  })
})

describe("disk cache", () => {
  const body = '{"rows":[]}'
  const hash = hashOf(body)
  const blob = `${BASE}/snapshots/blobs/${hash}.json`

  function counting(answers: Record<string, string>): { fetcher: Fetcher; calls: string[] } {
    const calls: string[] = []
    return {
      calls,
      fetcher: (url) => {
        calls.push(url)
        const answer = answers[url]
        return Promise.resolve(
          answer === undefined ? new Response(null, { status: 404 }) : new Response(answer),
        )
      },
    }
  }

  it("stores a content-addressed file under its sha256 and answers from disk afterwards", async () => {
    const source = counting({ [blob]: body })
    const fetcher = diskCachedFetcher(source.fetcher, path.join(directory, "cache"))
    expect(await text(await fetcher(blob))).toBe(body)
    expect(await readdir(path.join(directory, "cache"))).toEqual([hash])
    expect(await text(await fetcher(blob))).toBe(body)
    expect(
      await text(await diskCachedFetcher(source.fetcher, path.join(directory, "cache"))(blob)),
    ).toBe(body)
    expect(source.calls).toEqual([blob])
  })

  it("always asks the source for the pointer files, which change in place", async () => {
    const pointer = `${BASE}/snapshots/preview/current.json`
    const index = `${BASE}/snapshots/versions/index.json`
    const source = counting({ [pointer]: "p", [index]: "i" })
    const fetcher = diskCachedFetcher(source.fetcher, path.join(directory, "cache"))
    for (const url of [pointer, pointer, index]) await fetcher(url)
    expect(source.calls).toEqual([pointer, pointer, index])
    await expect(readdir(path.join(directory, "cache"))).rejects.toThrow()
  })

  it("drops a stored file that no longer matches its name and fetches it again", async () => {
    const cache = path.join(directory, "cache")
    await mkdir(cache)
    await writeFile(path.join(cache, hash), "corrupted")
    const source = counting({ [blob]: body })
    expect(await text(await diskCachedFetcher(source.fetcher, cache)(blob))).toBe(body)
    expect(source.calls).toEqual([blob])
    expect(await readFile(path.join(cache, hash), "utf8")).toBe(body)
  })

  it("passes on what the source sent without storing a wrong body or an error", async () => {
    const cache = path.join(directory, "cache")
    const wrong = counting({ [blob]: "not the hashed content" })
    expect(await text(await diskCachedFetcher(wrong.fetcher, cache)(blob))).toBe(
      "not the hashed content",
    )
    const absent = counting({})
    expect((await diskCachedFetcher(absent.fetcher, cache)(blob)).status).toBe(404)
    await expect(readdir(cache)).rejects.toThrow()
  })
})
