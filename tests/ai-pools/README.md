# AI deck pools

Deck pools for comparing AI strategies: both designs are scheduled on the same decks with the
same weights. `sve-selfplay schedule` reads them; the file format, how a deck is admitted and
how a schedule draws from a pool are in the
[sve-selfplay README](../../sim/selfplay/README.md#deck-pools).

| File               | Pool                       |
| ------------------ | -------------------------- |
| `2026-12-06.jsonl` | 22 Japanese Standard decks |

A file is named by the date its first line states, which is the day whose restrictions its
decks are held to. A pool that results were measured on is not edited: another selection of
decks or weights is a new file under its own date.
