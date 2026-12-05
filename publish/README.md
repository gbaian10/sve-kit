# sve-publish

Image production and text export have independent upload commands. Run them in
order: **images upload → snapshot upload → optional collection**. A text-only
update needs only snapshot upload. One maintainer runs these operations serially;
image builds, uploads and either collector must not overlap. No credentials,
account, bucket or CDN hostname are stored in the repository or passed through CI.
Preview entries remain development data; formal releases still need #34's gates.
Scanner releases (`scan upload`) are independent of card data and can run at any time.

## Image handoff and inventory

A successful `sve-carddb images build-index` prints `image_upload`, pointing to
`image-upload/<sha256>.json` in its public output root. This canonical description
contains `format: sve-image-upload-v1`, `image_index_sha256`, producer `revision`
and sorted `objects`. Each object has exactly `key`, `version`, `sha256`, `bytes`.
Hashes come from verified producer outputs, without rereading unchanged bitmaps.
Private source URLs, evidence, paths and media state never enter this description.
Only a successful build's description and unchanged image output root may be used.

Each bucket independently records successful uploads in `_publish/images.json`:

```json
{
  "format": "sve-publish-images-v1",
  "objects": [
    {
      "bytes": 30590,
      "key": "images/card_s/123.webp",
      "sha256": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "version": 7
    }
  ]
}
```

The wire format is canonical JSON, sorted by key with unique keys. Versions and
sizes are positive integers; only the three public WebP namespaces are accepted.
Unknown formats, extra fields, malformed JSON or invalid metadata stop execution.
The inventory contains only public image information: production CDN readers may
fetch it. The development Worker refuses `_publish/`; publication uses S3 directly.
The inventory is neither a source archive nor a replacement for version-state backups.

## Dry-run

```bash
uv --directory publish run sve-publish images upload \
  --image-upload '/explicit/image-output/image-upload/<sha256>.json' \
  --image-dir /explicit/image-output --dry-run
uv --directory publish run sve-publish snapshot upload \
  --export-dir /explicit/text-output --dry-run
```

Dry-run is the default. Without an image scope, both commands open no HTTP client, read no credentials,
write nothing and never open bitmaps. Image dry-run checks the description;
snapshot dry-run checks the pointer, manifest hash/schema, JSON hashes/lengths,
Brotli decoding, reader join and reference closure, then reports image requirements.
It also requires each region's construction index at `construction/<manifest hex>/<region>.json`,
in the supported format, canonical and naming the same data version, manifest and region;
an export without one cannot be published.
Remote differences and readiness are unknown offline. `--export-dir` takes
precedence over `SVE_EXPORT_DIR`; a non-empty absolute root is required.

### Scoped image upload

Image production and upload both accept repeated `--scope BP22 --scope PR` and
`--printing-id p:…` selectors, taking their union. Scope names are exact registry
`home_set_id` values. Unknown scopes or unregistered printing IDs stop preparation.
The producer prints `image_scope`, a canonical `image-scope/<sha256>.json` public
membership file. It pins the exact image-upload description and maps printing IDs
and home sets to fixed keys; the reader requires complete, unique key coverage.

```bash
uv --directory publish run sve-publish images upload \
  --image-upload '/explicit/image-output/image-upload/<sha256>.json' \
  --image-dir /explicit/image-output \
  --scope-manifest '/explicit/image-output/image-scope/<sha256>.json' \
  --scope BP22 --scope PR --dry-run \
  --remote-inventory /explicit/downloaded-images.json
```

A scoped dry-run compares against `_publish/images.json`. With
`--remote-inventory`, it reads a downloaded inventory without credentials or HTTP;
otherwise it needs the account, bucket and credentials and performs a read-only
inventory GET. It never opens bitmaps or writes remote objects. `changed_keys`
lists selected metadata changes, `transfer_keys` lists selected new/changed bytes,
and `outside_scope_differences` reports every excluded missing, changed or
remote-only key. A downloaded inventory describes the bucket at download time.

For execution, omit `--remote-inventory` and use `--execute` with the same selectors
and scope manifest. Only selected keys and claims can change. Excluded differences
are reported and their remote bytes and inventory rows are preserved, including
excluded newer versions. Version rollback and changed bytes without a new version
remain errors for selected keys. Snapshot readiness still requires the complete
inventory to match, so excluded differences may require widening the scope before
snapshot upload. Without selectors, existing upload and offline dry-run behavior
remain unchanged. For scoped production and previous-index inputs, see the
[image-index contract](../docs/schema/images/image-index.md#指定產圖範圍).

For the bucket's first baseline, omit selectors to populate the complete inventory.
A scoped upload against a missing inventory records only selected keys and reports
all excluded keys as missing; it does not establish complete snapshot readiness.

## Execute

```bash
uv --directory publish run sve-publish images upload \
  --image-upload '/explicit/image-output/image-upload/<sha256>.json' \
  --image-dir /explicit/image-output \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
uv --directory publish run sve-publish snapshot upload \
  --export-dir /explicit/text-output \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
```

Agents and CI never execute against a real service. The maintainer selects the
account/bucket explicitly or through `R2_ACCOUNT_ID`/`R2_DEV_BUCKET`. Only
`SVE_R2_ACCESS_KEY_ID` and `SVE_R2_SECRET_ACCESS_KEY` supply credentials; no secret
file, AWS profile, metadata service or ambient credentials are read.

Image upload reads the inventory once and compares descriptions. Identical rows
need no PUT or bitmap read. A lower version or different bytes under the same
version is refused. A new version with identical bytes changes only the inventory.
Before overwriting, a conditional inventory write removes all affected existing
rows, including version-only changes. Only new/changed candidates are read locally,
checked against SHA-256 and length, then PUT with contractual headers. There are
no per-image GETs, HEADs or read-backs. Only after all candidates succeed are new
rows conditionally committed, preserving unrelated remote rows.

Missing inventory (404) means a first baseline: upload all described images even
if the bucket already contains them. Other failures never mean an empty inventory.
Control writes use ETag conditions and read-back; an uncertain PUT response is
resolved by reading that control file only. A conflict stops execution. Images
use explicit ordinary overwrites under the single-writer rule; JSON stays create-only.
The inventory format also represents the image-header contract: future header
changes require an explicit retransmission/migration, even when hashes match.

Snapshot upload requires every referenced image's exact version and byte length
in the inventory. Missing/older rows require images upload; newer rows require a
text rebuild with the current image index. No bitmap directory is needed. Snapshot
upload reads the remote current/previous manifests, verifies their hash, schema
and index identity, and trusts their declared JSON closures as already uploaded.
Only new raw JSON and Brotli representations are sent, with conditional create-only
PUTs. There is no per-file GET or read-back on a normal upload. A 412 collision
downloads that one key: identical bytes and contractual headers count as completed;
different content stops publication. An already-current export checks image readiness
and returns without synchronizing JSON objects.

Construction indexes sit outside the manifest closure, so every upload, current or not, reads each
index key once: a missing one is created, an identical one counts as done, and different bytes stop
publication. A rerun therefore completes an index that an earlier upload did not write.

Raw and `.br` keys are compared independently; an old raw-only descriptor does
not imply its compressed sibling exists. Reused descriptors must agree on raw
length and any declared Brotli length. A conflicting length stops before any PUT.
The manifest's own optional `.br` has no descriptor, so it is always a create-only
candidate when uploading that manifest, with the same collision recovery. The
`changes_ref` descriptor is included; `changes.from` never recurses to a third version.
Missing or damaged retained manifests stop publication. Objects deleted outside
the tool are not repaired by this manifest-based trust model. Reused objects are
not compared with the JSON header contract either: future JSON header changes
require an explicit retransmission/migration, even when hashes match.

The snapshot command rechecks the inventory, then conditionally
commits `snapshots/versions/index.json` last and reads it back. First revision is 1;
later versions retain the old current as previous. Reused versions with another
manifest and chronologically older exports are refused.

Neither command performs daily full-CDN verification. A successful image upload
claims origin PUT completion only (`cdn_verification: not_checked`). The maintainer
checks changed versioned URLs and repeats synthetic query/cache acceptance when
images or cache configuration change; see the [image contract](../docs/schema/images/image-variants.md).

### Failure and recovery

After a failure, stop and rerun **the same image description with the unchanged
image root** before switching producer batches or publishing snapshots. Missing
claims block snapshots. Already uploaded candidates may be retransmitted; no
per-file checkpoint is maintained. Unchanged successful reruns make zero PUTs.
Do not restore older batches after an interrupted overwrite: removed rows no
longer retain a complete version high-water history. Back up producer media state.

`--jobs` caps both object worker pools (default 16, minimum 1). A failure stops new
PUT admission and drains in-flight operations; admitted writes may still finish.
Progress goes to stderr every 100 completions or about five seconds; stdout is a
JSON summary. Each I/O has a 30-second timeout. Image PUTs retry transient failures
at most twice; conditional JSON writes are not retried and never fall back to plain PUT.
Responses are bounded to 128 MiB per object and 2 MiB
per list page. Errors omit response bodies and credentials; avoid wire logging.

| Object                          | Content-Type       | Cache-Control                          | Content-Encoding |
| ------------------------------- | ------------------ | -------------------------------------- | ---------------- |
| JSON                            | `application/json` | `public,max-age=31536000,immutable`    | none or `br`     |
| WebP                            | `image/webp`       | `public,max-age=86400,must-revalidate` | none             |
| version index / image inventory | `application/json` | `no-store`                             | none             |

## Collection

```bash
uv --directory publish run sve-publish snapshot gc \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --dry-run
uv --directory publish run sve-publish images gc \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --dry-run
```

GC dry-run is remote read-only and needs credentials; `--execute` deletes.
Snapshot GC retains current/previous JSON closures, optional manifest `.br` and the
current/previous construction indexes (optional, so snapshots published before indexes still collect);
indexes of other manifests are candidates,
without reading images, image inventory or current payload joins. Image GC reads
current's verified payloads to derive image references, retains current images
only, and uses paginated LIST to find unretained images including upload orphans.
It refuses missing retained objects/claims, conditionally removes candidate claims
**before DELETE**. Both collectors reread the version index before each batch of
at most 100 objects and stop if it changed. The batch limit accounts for R2
processing speed and the 30-second read timeout. After an interruption, rerun the same
GC command: remaining candidates, including unadvertised image orphans, are listed
again. Neither collector deletes
`_publish/images.json`, source history or local evidence. `changes.from` never
retains a third snapshot. `--namespace` accepts only that command's exact prefixes.

Progress uses plain text on stderr: `GC: 1458 candidates`, then
`GC: 100/1458 deleted` after each successful batch. Dry-run prints only the
candidate count there; stdout remains the final JSON for piping to `jq`.
If a batch response reports object errors, GC stops with the failed count;
inspect the failure and rerun to collect the remaining objects.

GC never runs automatically. Do not run it between images upload and snapshot
upload: current does not yet retain the next images. If collected then, their
missing inventory claims block publication and images upload restores them.
Tool-external edits/deletions can invalidate claims and are outside this trust
model. To repair, delete `_publish/images.json` while no writers run; the next
images upload then treats the bucket as a first baseline and reuploads every
described image. ETag conditions detect conflicts, not a distributed lock.

## Scanner release

`python -m sve_scan release` writes one folder holding `manifest.json`, `models/` and `index/`, laid
out as the [scanner artifact contract](../docs/schema/scan/artifacts.md) (`format: 1`). Pass that
folder; its files are published under `scan/`. Every run publishes the whole release, with no deltas.

```bash
uv --directory publish run sve-publish scan upload /explicit/scan-release
uv --directory publish run sve-publish scan upload /explicit/scan-release \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
```

Dry-run is the default and fully offline. Both modes first check that the manifest is format 1 and
readable by the site (positive versions and sizes, `det.input` a multiple of `det.stride`, finite
scoring values, only `jp`/`en` indexes, each index built for `rec.version`, index sizes matching
`count`), and that every referenced file exists as a regular file, is named
`models/<sha256>.onnx` or `index/<sha256>.{i8,scale,hub,json}` by its own SHA-256, and has the
declared bytes. Each card list also needs its `.json.br` copy, which must decode to the same bytes
and be `stored_bytes` long. Any mismatch stops before a credential is read. Stdout reports `det-N`, `rec-N`,
each edition's `data_version` and card count, file count, bytes and the manifest SHA-256.

Execute lists `scan/models/` and `scan/index/` once and uploads only the absent files, each reread
and rehashed just before its create-only PUT. Their names are content hashes, so a listed model or
vector key counts as complete. A listed card list is read back and must match the Brotli copy and
its headers; a different object (such as an older uncompressed upload) stops the run. After every file succeeds, `scan/manifest.json` is written last with an ETag condition
and read back; an identical manifest is left alone. A failure leaves the previous manifest current;
rerun the same folder. A manifest changed by another writer stops the run.

| Object                                                     | Content-Type               | Cache-Control                       |
| ---------------------------------------------------------- | -------------------------- | ----------------------------------- |
| `scan/models/*.onnx`, `scan/index/*.{i8,scale,hub}`        | `application/octet-stream` | `public,max-age=31536000,immutable` |
| `scan/index/*.json` (Brotli bytes, `Content-Encoding: br`) | `application/json`         | `public,max-age=31536000,immutable` |
| `scan/manifest.json`                                       | `application/json`         | `no-store`                          |

Files of earlier releases stay in the bucket: no collector covers `scan/` yet, and cleaning them up
needs a separate, maintainer-approved change.

## Maintainer development rehearsal

Before deployment acceptance, record real inventory size and timings; confirm
first baseline then zero image PUT/GET on rerun, a text-only upload without image
mounts, and controlled small synthetic overwrite/GC interruptions with same-input
recovery. Verify R2 conditional control writes, dev `_publish/` denial after login,
Access protection before login, and changed `?v=` URLs/browser/SW cache behavior.
Offline fake-SDK tests do not establish platform configuration or deployment success.

## Development

```bash
uv sync --all-packages
uv --directory publish run ruff check
uv --directory publish run ruff format --check
uv --directory publish run mypy
uv --directory publish run pytest -n 4 --cov
```

Production imports only `sve_carddb.export.read_api` from the editable workspace
`sve-carddb` dependency. Synthetic fixtures use real producers and fake SDK transports. Tests
block external networking and writes outside pytest temporary roots, except
coverage/bytecode artifacts. Combined line/branch coverage must reach 92%.
