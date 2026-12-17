# Construction adoption

`adoption.prepare(root, repository, revision, settings)` reads the immutable
`authored/construction-adoptions/` entry at the pinned revision, requires the
review reports and their backups, and replays the official current-list sources.
`Prepared.populate(db, build)` then writes the confirmed profiles, copy-limit
restrictions with their members, and coverage windows inside the caller's
transaction. The build configuration must pin the complete adoption
(`Prepared.configuration()`).

The contract, accepted kinds and review requirements are in
[construction adoption](../../../../../docs/schema/domains/construction-adoption.md).
