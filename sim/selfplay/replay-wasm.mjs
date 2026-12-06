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
  if (record.strategies == null) return undefined
  // As `strategy::drawn` of the crate: strategies draw from a digest of the match's seed.
  const seed = createHash("sha256")
    .update(`sve-selfplay strategies ${String(record.seed)}`)
    .digest()
    .readBigUInt64BE(0)
  const seat = (name, kind) =>
    kind === "random" ? SeatStrategy.random(name, seed) : SeatStrategy.basic(name)
  return { p1: seat("p1", record.strategies[0]), p2: seat("p2", record.strategies[1]) }
}

/**
 * How the last messages say the match stands for the seats that were told; `asked` keeps the
 * open question for each seat so the referee can answer from its current options.
 */
function standing(deliveries, before, asked) {
  const error = deliveries.find(({ message }) => message.kind === "host_error")
  if (error !== undefined) return `host_error: ${String(error.message.reason)}`
  const kinds = []
  for (const { seat, message } of deliveries) {
    if (message.kind !== "update") continue
    kinds.push(message.input.kind)
    if (message.input.kind === "question") asked.set(seat, message.input.question)
    else asked.delete(seat)
  }
  if (kinds.includes("finished")) return "finished"
  if (kinds.includes("engine_fault")) return "engine_fault"
  return kinds.length === 0 ? before : "unfinished"
}

function replay(record) {
  const micros = []
  if (record.strategies != null) {
    if (!Array.isArray(record.strategies) || record.strategies.length !== 2) {
      return { end: "replay: expected one strategy per seat", micros }
    }
    // A seed JSON.parse rounded would seat other random players than the record's.
    if (!Number.isSafeInteger(record.seed) || record.seed < 0) {
      return {
        end: "replay: the strategy seed must be a nonnegative safe integer",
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
  const asked = new Map()
  let end = standing(JSON.parse(session.start()), "unfinished", asked)
  for (const [index, step] of record.steps.entries()) {
    if (end === "finished") {
      end = "replay: the match ends before the record does"
      break
    }
    if (end.startsWith("host_error") || end === "engine_fault") break
    const request = `r${String(index)}`
    let deliveries
    const question = asked.get(step.seat)
    const ruled =
      strategies !== undefined && record.first_player != null && question?.use === "first_player"
    if (strategies === undefined || ruled) {
      if (ruled) {
        const option = question.shape.options?.find(
          ({ value }) => value.kind === "seat" && value.player === record.first_player,
        )
        if (
          option === undefined ||
          !isDeepStrictEqual(step.command, {
            kind: "answer",
            question_id: question.id,
            answer: { kind: "choose", chosen: [option.id] },
          })
        ) {
          end = `replay: step ${String(index)} differs from the scheduled first-player ruling`
          break
        }
      }
      const message = JSON.stringify({ kind: "submit", request_id: request, command: step.command })
      const start = performance.now()
      const text = session.submit(step.seat, message)
      micros.push(Math.round((performance.now() - start) * 1000))
      deliveries = JSON.parse(text)
    } else {
      if (!asked.has(step.seat)) {
        end = `replay: step ${String(index)} is not from the seat with the open question`
        break
      }
      const start = performance.now()
      const text = session.consult(step.seat, request, strategies[step.seat])
      micros.push(Math.round((performance.now() - start) * 1000))
      const told = JSON.parse(text)
      if (told === null) {
        end = `replay: step ${String(index)} got no answer`
        break
      }
      // The strategy must send the recorded command again.
      // The record and the host do not write a command's keys in the same order.
      if (!isDeepStrictEqual(told.sent, step.command)) {
        end = `replay: step ${String(index)} is not the submission the record states`
        break
      }
      deliveries = told.deliveries
    }
    const receipt = deliveries.find(({ message: sent }) => sent.kind === "receipt")
    end = standing(deliveries, end, asked)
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
let namedDivergence = false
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
  if (result.end.startsWith("replay")) {
    diverged += 1
    if (record.strategies != null) namedDivergence = true
  }
  appendFileSync(
    output,
    `${JSON.stringify({ seed: record.seed, end: result.end, engine_micros: result.micros })}\n`,
  )
}
prepared.free()
if (diverged > 0) {
  console.error(
    namedDivergence
      ? `records with replay differences: ${String(diverged)}`
      : `${String(diverged)} records did not replay to their receipts`,
  )
  process.exit(1)
}
