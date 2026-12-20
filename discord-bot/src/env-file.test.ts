import { describe, expect, it } from "bun:test"

import { parseEnv } from "./env-file"

describe("a KEY=value file", () => {
  it("gives its lines, skipping comments, blanks and stray text", () => {
    expect([
      ...parseEnv("A=1\n# B=2\n\n export C = \"x y\" \nD='q#v' # comment\nnot a line\nE=\r\nF=a=b"),
    ]).toEqual([
      ["A", "1"],
      ["C", "x y"],
      ["D", "q#v"],
      ["E", ""],
      ["F", "a=b"],
    ])
  })
})
