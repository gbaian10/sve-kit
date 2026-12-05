# Offline card extraction

`parse.pages.extract_jp.extract_card` transcribes Japanese pages. `parse.pages.extract_en.extract_card`
first validates the exact English page number, then transcribes every physical
face. It retains all info labels (including unknown labels), raw stat strings,
exact image `src`, credits, speech, page notices, product hints, related card
links and Q&A titles/questions/answers. Dates and Q&A titles remain source text;
this layer does not infer missing dates or resolve product identities.

EN `Face.raw_text` retains the complete rendered effect, including separator
lines. `Face.text` is the part before the first separator; `Face.sections`
retains every later section, including empty sections. Missing effect/speech
nodes are `None`; present empty nodes are empty strings. Traits retain both the
original `Trait` value and the list split at the EN slash delimiter with surrounding
spaces (`" / "`). Numbers
such as `-` or leading zeros are never coerced here.

## EN definitions in speech

Some English pages put token, equipment and crest definitions in `.speech`.
The parsed document preserves that container as transcribed. The text plan skips
speech lines that exactly match a line of the same face's main text or rules sections.
It recognizes headers with class and cost icons followed by a name and card type,
or a class icon followed by a `Crest:` header. It appends their lines as a rules section
before building wording comparisons and snapshots. Any remaining lines supply
the printing's flavor text, which is absent when no lines remain. The same
classification runs on archived pages and on admitted parsed inputs.

## EN text rendering and registry projection

The measured historical EN renderer emits text icons as
`{filename_stem|alt}`. The stem comes from the source URL's path basename with
its last extension removed; query/fragment do not enter it. Both the original
alt and spelling/case of the stem are preserved. `<br>` becomes a newline;
block elements start a new line and horizontal whitespace is collapsed.
An icon without a nonempty src, alt or filename stem fails extraction. There
is no fallback renderer that silently drops unknown icons.

`domains.registry.projection` explicitly maps JP and EN records to the domain
`Card` for `registry-observation-v2`. JP traits come from the parser, including
compound traits as one item. EN retains parsed traits, text and sections
separately; absent traits are `[]`. Every face field and its default is explicit,
and source face order remains intact. Page hints, dates and credits stay in the
full extraction record, outside the registry identity projection. Hashes use
`core.json.canonical` and `core.json.digest`; there is one accepted observation
recipe.

## Sealed extraction

```bash
SVE_DATA_DIR=/tmp/sve-test-data uv --directory carddb run sve-carddb archive extract-cards \
  /path/to/archive 'sha256:<64-hex>' /tmp/en-records.jsonl \
  --store-id example --region en
```

`--region` defaults to `jp`; only `jp` and `en` are supported. The command
verifies the sealed batch and reads its immutable manifest snapshot, never the
live manifest or latest cache. It writes derived JSONL atomically outside the
store. Missing/failed sources stay in the report, and the CLI exits nonzero.
Parse failures report exception types without echoing source text.

These records are extraction inputs, not public snapshots or new authored
truth. Use the [regional evidence providers](../domains/registry/preview/README.md) to
verify registry identity observations and preserve the shared raw-source/build
input contract. Matching both observation hashes does not establish cross-region
text equivalence, correction adoption, review scope or release readiness.
