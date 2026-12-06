import {
  initSync,
  PreparedMatch,
  SeatStrategy,
} from "../../../../web/src/battle/engine/generated/engine.js"

// Vitest uses a Node Worker. A browser module Worker receives the same messages on self.
const port = globalThis.self ?? (await import("node:worker_threads")).parentPort
port.onmessage = ({ data }) => {
  initSync({ module: data.wasm })
  const prepared = new PreparedMatch(data.inputs, data.programs)
  try {
    const session = prepared.open(JSON.stringify(data.setup))
    const strategies = data.seats.map((named, index) => {
      const seat = index === 0 ? "p1" : "p2"
      return named.strategy === "random"
        ? SeatStrategy.random(seat, BigInt(named.seed))
        : SeatStrategy.basic(seat)
    })
    try {
      const start = session.start()
      const answers = data.actors.map((seat, index) =>
        session.consult(seat, `r${String(index)}`, strategies[seat === "p1" ? 0 : 1]),
      )
      port.postMessage({ start, answers })
    } finally {
      for (const strategy of strategies) strategy.free()
      session.free()
    }
  } finally {
    prepared.free()
  }
}
