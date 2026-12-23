# Effect DSL

The [author 1.0 contract](../docs/dsl/author-contract-1.0.md) specifies separate
`author_effect_set` and `effect_body_shard` entries. Persisted handwritten inputs
use format 2 through [author-storage.schema.json](author-storage.schema.json) and
[effect-body-storage.schema.json](effect-body-storage.schema.json).
[program.schema.json](program.schema.json) defines the expanded public DSL 1.0
programs carried by [snapshot formats](../docs/schema/export/snapshot-format.md)
4.1.0, 4.2.0 and the 4.3.0 candidate. Changes to author ability variants must also
update this schema. Its closed public shapes exclude author and source evidence.
Direct admission uses `admission: light | shared` on a card, use or named body.
Equivalent wording may share a body without a frame adapter or machine anchors.
Whole-card line coverage, permanent identities, schema and runtime support remain
required. See [authoring tools](../docs/dsl/authoring-tools.md).

The [keyword registry](../docs/schema/domains/keyword-mechanics.md) supplies card
mechanic concepts and the engine's rule names. The Rust loader lowers published
expanded AST to checked IR. Execution admission is checked separately.

[author-nodes.schema.json](author-nodes.schema.json) defines the closed author
graph: ability heads, costs, targets, actions, expressions, conditions, events,
history and effects, plus the leaf parameters of named bodies. Its root rejects
standalone documents; select a named `$defs` entry. The schemas are the only
grammar authority; [docs/dsl](../docs/dsl/README.md) records the rule semantics
that a schema cannot express. Passing the schema does not establish binding
scope, event-field availability, singleton cardinality or execution support;
lowering and runtime admission check those separately.

[effects-index.schema.json](effects-index.schema.json) defines the complete
`format: 1, kind: effects_index` envelope and record syntax. All schemas use JSON
Schema 2020-12. The `AuthorSchemas` reader in
`carddb/src/sve_carddb/domains/effects/author_inputs.py` takes the explicit schema
directory and validates inputs with local resources only. CardDB and the Rust
lowerer use the same expanded schema profile, which rejects residual parameter
and generated ability nodes.

The reader rejects non-JSON YAML values, unsafe numbers, duplicate/non-string
keys, unknown fields, wrong envelope versions and duplicate index card/scope
pairs. Diagnostics expose structural paths and available YAML coordinates without
source excerpts.

## Direct author handoff

The storage schemas cover format 2 main shards and named bodies. `load_author_set`
checks the two-way index closure and unique body editions. The current build
supplies permanent JP identities, current revisions and the complete rule-line
inventory.

Named bodies substitute declared parameters before expanded-schema validation.
The expanded profile shares the author graph through dynamic anchors and
excludes parameter and generated branches recursively. Each expanded ability
carries a direct position in its permanent face. Independent keyword declarations
retain their original order and direct source coordinates.

`CardAccepted.lowering_input()` hands Rust the expanded tree, permanent identity
and complete face and line inventory. `ExpandedLowerer.lower_current` checks the
coverage and lowers the supported ability shapes. Game admission checks the
whole card before using it in a match. The author and runtime interfaces are
specified in the [author contract](../docs/dsl/author-contract-1.0.md).
