# sim

Rust crates for the rules engine and battle tools. The shared [website](../web/README.md) hosts the card browser, deck builder and game board.

- `battle-contract/` — wire types of the battle contract; the web types and validator are generated from them
- `engine/` — rules engine shared by the server, the browser (WASM) and desktop builds
- `battle-host/` — local match host: one ordered channel per seat over one engine authority, run in the browser Worker
- `scenario-runner/` — engine-neutral scenario runner
- `selfplay/` — self-play over the battle host: whole-catalogue decks, pinned baselines with a strategy per seat, invariants, replay records and timings; the engine benchmarks live here too

The planned `server/` will be the authoritative game server on the `ws.` subdomain.
