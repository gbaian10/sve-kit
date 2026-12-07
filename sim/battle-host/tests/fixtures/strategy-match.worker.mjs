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
    // A kind that supposes assumes the setup's decks, in seat order, as the Worker does.
    const strategies = data.seats.map((named, index) =>
      SeatStrategy.create(
        index === 0 ? "p1" : "p2",
        named.strategy,
        SeatStrategy.supposes(named.strategy)
          ? prepared.assume(JSON.stringify(data.setup.decks))
          : undefined,
        BigInt(named.seed ?? 0),
        "{}",
      ),
    )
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
