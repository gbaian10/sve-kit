// Replays self-play records on the WebAssembly battle host and writes the time of every
// submission, in the shape of `sve-selfplay replay`. See the crate README.
import { createHash } from "node:crypto"
import { createRequire } from "node:module"
import { appendFileSync, readFileSync, writeFileSync } from "node:fs"
import path from "node:path"
import { isDeepStrictEqual } from "node:util"

const [glue, inputs, programs, records, output] = process.argv.slice(2)
if (output === undefined) {
  console.error(
    "usage: node replay-wasm.mjs <sve_battle_host.js> <inputs.json> <programs.json> <records.jsonl> <timings.jsonl>",
  )
  process.exit(2)
}

// wasm-bindgen's nodejs target emits CommonJS.
const { PreparedMatch, SeatStrategy } = createRequire(import.meta.url)(path.resolve(glue))
const prepared = new PreparedMatch(readFileSync(inputs, "utf8"), readFileSync(programs, "utf8"))

/** Fresh strategies for a record that names them, by seat; `undefined` for a record of commands. */
function seated(record) {
  if (record.strategies === undefined) return undefined
  // As `strategy::drawn` of the crate: strategies draw from a digest of the match's seed.
  const seed = createHash("sha256")
    .update(`sve-selfplay strategies ${String(record.seed)}`)
    .digest()
    .readBigUInt64BE(0)
  const seat = (name, kind) =>
    kind === "random" ? SeatStrategy.random(name, seed) : SeatStrategy.basic(name)
  return { p1: seat("p1", record.strategies[0]), p2: seat("p2", record.strategies[1]) }
}

/** How the last messages say the match stands for the seats that were told. */
function standing(deliveries, before) {
  const error = deliveries.find(({ message }) => message.kind === "host_error")
  if (error !== undefined) return `host_error: ${String(error.message.reason)}`
  const kinds = deliveries
    .filter(({ message }) => message.kind === "update")
    .map(({ message }) => message.input.kind)
  if (kinds.includes("finished")) return "finished"
  if (kinds.includes("engine_fault")) return "engine_fault"
  return kinds.length === 0 ? before : "unfinished"
}

function replay(record) {
  const micros = []
  if (record.strategies !== undefined) {
    // A seed JSON.parse rounded would seat other random players than the record's.
    if (!Number.isSafeInteger(record.seed)) {
      return {
        end: "replay: the seed is too large to seat the record's strategies exactly",
        micros,
      }
    }
    const unknown = record.strategies.find((kind) => kind !== "random" && kind !== "basic")
    if (unknown !== undefined) {
      return { end: `replay: this script cannot seat the strategy ${String(unknown)}`, micros }
    }
  }
  let session
  try {
    session = prepared.open(JSON.stringify(record.setup))
  } catch (error) {
    // A trap is not a refusal: let the caller record it and stop using this instance.
    if (error instanceof WebAssembly.RuntimeError) throw error
    // The host throws its stage code when the decks do not open.
    return { end: `load: ${String(error.message)}`, micros }
  }
  const strategies = seated(record)
  let end = standing(JSON.parse(session.start()), "unfinished")
  for (const [index, step] of record.steps.entries()) {
    const request = `r${String(index)}`
    let deliveries
    if (strategies === undefined) {
      const message = JSON.stringify({ kind: "submit", request_id: request, command: step.command })
      const start = performance.now()
      const text = session.submit(step.seat, message)
      micros.push(Math.round((performance.now() - start) * 1000))
      deliveries = JSON.parse(text)
    } else {
      const start = performance.now()
      const text = session.consult(step.seat, request, strategies[step.seat])
      micros.push(Math.round((performance.now() - start) * 1000))
      const told = JSON.parse(text)
      if (told === null) {
        end = `replay: step ${String(index)} got no answer`
        break
      }
      // The strategy must give the recorded submission again; a typed reply has no command.
      // The record and the host do not write a command's keys in the same order.
      if (!isDeepStrictEqual(told.sent, step.command ?? null)) {
        end = `replay: step ${String(index)} is not the submission the record states`
        break
      }
      deliveries = told.deliveries
    }
    const receipt = deliveries.find(({ message: sent }) => sent.kind === "receipt")
    end = standing(deliveries, end)
    // A stopped host answers nothing more; the commands left in the record are not a divergence.
    if (end.startsWith("host_error")) break
    if (receipt?.message.result !== step.result) {
      end = `replay: step ${String(index)} got ${String(receipt?.message.result)}`
      break
    }
  }
  session.free()
  strategies?.p1.free()
  strategies?.p2.free()
  return { end, micros }
}

writeFileSync(output, "")
let diverged = 0
for (const line of readFileSync(records, "utf8").split("\n")) {
  if (line === "") continue
  // A line of failures.jsonl wraps its record; a line of records.jsonl is one.
  const entry = JSON.parse(line)
  const record = entry.record ?? entry
  let result
  try {
    result = replay(record)
  } catch (error) {
    // A trap leaves the instance unusable: keep what was measured and stop.
    appendFileSync(
      output,
      `${JSON.stringify({ seed: record.seed, end: `panic: ${String(error)}`, engine_micros: [] })}\n`,
    )
    process.exit(1)
  }
  if (result.end.startsWith("replay")) diverged += 1
  appendFileSync(
    output,
    `${JSON.stringify({ seed: record.seed, end: result.end, engine_micros: result.micros })}\n`,
  )
}
prepared.free()
if (diverged > 0) {
  console.error(`${String(diverged)} records did not replay to their receipts`)
  process.exit(1)
}
