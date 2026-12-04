# Catalog and construction names

The authored catalog loader checks current vocabulary, aliases and symbols against
their reviewed sources. See the [adoption contract](../../../../../docs/schema/domains/catalog-route-adoption.md).

Construction names use `(region, exact official name)`. Adopted current names
take precedence; when effects are pending but every observed name is identical,
that name can still form the construction group. Conflicting observed names
without current remain unresolved. Derived IDs are `rn:v1:` followed by the full
SHA-256 of canonical `[region, official_name]`; reuse must match exact content.
No trimming, Unicode folding, translation, card merging, or deck copy counting
occurs here. The special-name projector requires a physical face in the requested
region and exact reuse of its binding. Physical double-face counting belongs
to the pinned construction rules.
