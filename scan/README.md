# scan: card scanner models and card index

The gallery, models and card indexes behind phone card scanning (aiming at one card, or reading a laid-out deck
photo) are produced here. Inference itself runs in
`web` (ONNX Runtime in the browser); the Python inference here only serves evaluation and labelling, and the
web client is the reference.

- **Corner finder** (det): 256×256 input, finds the four corners of every card in view
- **Recogniser** (rec): a straightened card → a 256-dimensional vector. `rec-1` is the large model and the
  teacher for the small `rec-s1`
- **Card index**: vectors of every card image (int8), hub correction values and the card list, built for each
  recogniser and card edition (jp / en)

The artifact format is specified in [docs/schema/scan/artifacts.md](../docs/schema/scan/artifacts.md). What the
models are built from, their licenses, evaluation and limitations are in [MODEL_CARD.md](MODEL_CARD.md).

`scan/` is its own uv project, outside the root workspace (PyTorch stays out of carddb's environment). It reads
exports only through `sve_carddb.export.read_api`, as `publish/` does.

It also turns phone photos of physical cards into card images, for cards the official sites never published
(see [Card photos](#card-photos)).

## Common tasks

Commands below are `python -m sve_scan …` run as `uv --directory scan run python -m sve_scan …`, with the three
variables of "Where data lives" set. `rec-ft2` and `det-e` stand for the work-folder file names of the current
models. Set `SCAN_RELEASE_DIR` to the absolute path for the release folder in the examples below.

### New cards or a new card data version (models unchanged)

The models need no retraining (about 8% of cards are held out of training to keep checking that). Rebuild both
indexes from the new export before publishing:

```bash
python -m sve_scan gallery                                            # card images of the export
uv --directory scan run --group train python -m sve_scan rec-hub mobilenetv3_large_100.ra_in1k rec-ft2
uv --directory scan run --group train python -m sve_scan rec-hub mobilenetv3_small_100.lamb_in1k rec-s1
python -m sve_scan index rec-ft2                                      # index/rec-ft2/{jp,en}.* and build.json
python -m sve_scan index rec-s1
python -m sve_scan release "$SCAN_RELEASE_DIR" 1 det-e 1 rec-ft2 --small 1 rec-s1
```

- `build.json` records the card data version and `rows_sha256`, which covers only the image rows (printing,
  face, image version); a fix to a card's name, class or art group leaves it unchanged. Whether users download
  anything again follows the release manifest: index files are named by their content hash, so only changed
  files are new
- The release step refuses an index built with another recogniser

### Check a model

```bash
python -m sve_scan eval-rec rec-ft2 <evaluation folder> ...          # recogniser, real photos
python -m sve_scan deck-label rec-ft2 det-e labels.json deck-rec-ft2   # deck photos of the held-out events
python -m sve_scan eval-deck deck-rec-ft2                             # deck recall from the step above
```

Give every model its own deck-label output folder: deck-label skips photos already in the folder and
eval-deck reads whatever is there, so a reused folder reports the earlier model. Compare with the numbers in
MODEL_CARD.md. Evaluate the large model against the preceding large model, and compare the small candidates on
the same photos and fixed deck labels. `eval-deck` scores against the
cards SIFT confirmed in that run; the model card's deck figure scores every model on the union of several runs,
so reproduce it on a fixed card set before comparing.

### Train a new model version

For a new corner finder, continue the latest stage using the [corner finder recipe](#4-corner-finder), evaluate
it, then increment the detector version in `release`.

For a new recogniser pair:

1. Train and validate the next large recogniser. Keep its checkpoint as the teacher for this generation.
2. Train a small student to align to the teacher and train a control with independently learned proxies. The
   two students can share the same augmented inputs and frozen teacher outputs in `rec-distill`.
3. Export both small candidates and give each its own hub values and index. Compare them on the same held-out
   photos and deck labels, then select the better one. The aligned student was selected for `rec-s1`.
4. Build each selected recogniser's `jp` and `en` index and release the large and small recognisers together.
   The small version follows its teacher's number, as in `rec-2` and `rec-s2`.

## Card photos

Some printed cards have no official image: event prizes, shop collaborations, cards with no card number.
`card-photo` turns a phone photo of one such card into an image like the official ones, ready to be a source
for the card image pipeline. It needs no models and no data folders.

```bash
python -m sve_scan card-photo photo.jpg --out <folder> --name 2024-chiba-a --template ep --size 918x1282
```

It writes `<name>-raw.jpg` (the photo turned so the card stands upright; keep it as the source of record and
reprocess from it) and `<name>.png` (the card at 63:88 with transparent rounded corners like the official
images; the image pipeline takes PNG sources). `--size 918x1282` is twice the official 459×641, so `card_l`
is an exact halving. The last line is `OK` or `RETAKE` with the reasons. Card photos are official artwork and
stay out of git like other card images.

### Shooting

One card out of its sleeve, flat on a plain wooden table with some table showing on every side.
Rest the phone on two equal stacks of books, lens over the gap, and use the camera's level and a timer so no hand
is over the card. Put the ceiling light on the far side of the card, not behind you: your body then casts no
shadow on it. If the table's glare falls on the card, move the card; any orientation works, the darker end
(the name bar) is taken as the bottom, and `--flip` turns the result 180° when that guess fails.

### What applies to which card

| Step                                                                                               | Every card | Pale-bordered cards | One frame design (`--template`) |
| -------------------------------------------------------------------------------------------------- | ---------- | ------------------- | ------------------------------- |
| Find the card, straighten it to 63:88, turn it upright                                             | ✓          |                     |                                 |
| Rounded corners like official images (3 mm radius, soft edge, faint outer ring)                    | ✓          |                     |                                 |
| Checks: phone tilt, card size in the photo, glare                                                  | ✓          |                     |                                 |
| White balance, soft-shadow removal and the uneven-light check, all measured on the border          |            | ✓                   |                                 |
| Tone range: border to official white, darkest 1% to a fixed black                                  |            | ✓ (no template)     |                                 |
| Name bar lightness pulled to the official value; a faded badge brought up toward it (at most 1.4×) |            |                     | ✓ (bordered cards only)         |

A card counts as pale-bordered when more than 80% of a band just inside its edge is pale; otherwise it is
full art and keeps the camera's colours. Full-art cards have no reference printed on them, so their colour and
evenness are only as good as the light; a foil card's glare moves with the camera and cannot be corrected.

Shared parts are what keep a series consistent: the darkest 1% depends on the art (black hair or blonde),
while a frame's name bar is the same ink on every card. To add a frame design, measure the 40th-percentile Lab
lightness of its name bar and the badge chroma on an official image of that frame, and add a `FrameTemplate`
in `sve_scan/card_photo/colour.py`. A template whose name bar is not dark on the photographed card is refused
rather than applied.

The quality report flags more than 15% uneven light on the border, more than 6% length difference between
opposite sides, a card under 800 px wide, or more than 3% of the card near clipping in any colour channel.
That last check is a possible-glare warning; saturated printed colours can trigger it too.

## Setup

```bash
uv --directory scan sync                  # light: index, release, evaluation of exported models, tests
uv --directory scan sync --group train    # adds PyTorch (CUDA 13.2 wheels) for training and export
uv --directory scan run pytest            # what CI runs; needs no GPU and no private data
```

- An old system cuBLAS leaking in through `LD_LIBRARY_PATH` crashes torch convolutions; train under
  `env -u LD_LIBRARY_PATH`
- Cap CPU and memory for long jobs (for example `systemd-run --user --scope -p CPUQuota=300% -p MemoryMax=12G`)

## Where data lives

Every location comes from the environment; the repo holds no machine paths.

| Variable          | Contents                                                                                     |
| ----------------- | -------------------------------------------------------------------------------------------- |
| `SVE_SCAN_EXPORT` | A public export root: `snapshots/` and `images/<size>/<int_id>.webp` (the gallery source)    |
| `SVE_SCAN_WORK`   | Generated files: gallery, banks, checkpoints, ONNX models, indexes, evaluation results, logs |
| `SVE_SCAN_DATA`   | Private photos and material derived from them; never published, never in the repo            |

Layout under `SVE_SCAN_DATA`:

| Path                                        | Contents                                                                                    |
| ------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `real/<folder>/manifest.jsonl`              | Labelled real photos, one row per photo: `{file, region, card_no, [conditions], [exclude]}` |
| `real/phone-2026-10-18/`, `real/det-train/` | The maintainer's own aim-frame saves and side-seat bursts, evaluation only                  |
| `web-x/sample-events-orig/<event>/`         | Deck photos from players' social media posts; `auto-labels/` holds classes and labels       |
| `web-det/pokemon-card-segmentation/`        | An open CC0 card segmentation set, real training data for the corner finder                 |

Data sources are described only as "second-hand marketplace listing photos" and "players' social media posts".
Texture banks and real photos are not distributed; only the code that builds the banks is published.

### Held-out evaluation

The six events listed in `sve_scan/splits.py` (posts within 8 days from the start) are the evaluation set: they
never feed training, corner labels or any texture bank. Photo folders used as texture sources never count as
evaluation. Run `labelcheck` on every new photo set first (hand labels run about 3% wrong).

## Pipeline

Every step is `uv --directory scan run python -m sve_scan <command>` (no argument lists the commands).
Use `--group train` for `rec-train`, `rec-distill`, `rec-export` and `rec-hub`. The tags below name files in the
work folder. Set the published versions (`rec-1`, `rec-s1`, `det-1`, …) at release.

### 1. Gallery

```bash
python -m sve_scan gallery          # gallery.json, gallery.npy, synthetic queries, gallery-meta.json
python -m sve_scan fetch-bg         # CC0 table textures
python -m sve_scan fetch-rooms      # CC0 indoor panorama crops
```

- The gallery is every approved, available printing face image of the export's snapshot (both editions); alt-art
  groups come from the snapshot's `art_id`
- `gallery-meta.json` records the snapshot's `data_version` and the identity of the image array; `gallery.npy` is
  rebuilt whenever a card, an image version or the order changes, and later steps refuse a mismatched array
- The asset downloads keep at least 2 seconds between requests and record each file's URL, fetch time, ETag and
  SHA-256 in the folder's `manifest.json`; a rerun keeps the earlier records

### 2. Texture banks (private data)

```bash
python -m sve_scan deck-label <rec tag> <det tag> labels.json <SVE_SCAN_DATA>/web-x/sample-events-orig/auto-labels/cards
python -m sve_scan texbank texbank.npz <folder> ...     # foil textures (second-hand listing photos)
python -m sve_scan sleeve-bank <out dir>                # sleeve glare layers (deck photos of non-evaluation events)
python -m sve_scan banks texbank.npz <out dir>/sleeve_material.npz realbank.npz procbank.npz
```

### 3. Recogniser

Train the large model (`rec-1`) in three stages:

```bash
# stage 1: from ImageNet weights, 40 epochs, foil textures only
SIBLINGS=art FRAME_P=0.6 FRAME_SMIN=0.4 HOLO_P=0.2 DEFOCUS_P=0.3 FOIL_P=0.3 REAL_P=0.4 TEXBANK=texbank.npz \
  python -m sve_scan rec-train mobilenetv3_large_100.ra_in1k 40 rec-base

# stage 2: continue stage 1 at 0.25x learning rate for 12 epochs; foil textures keep their share, sleeve glare
# and procedural layers come on top
INIT=rec-base LR_SCALE=0.25 SIBLINGS=art FRAME_P=0.6 FRAME_SMIN=0.4 HOLO_P=0.2 DEFOCUS_P=0.3 FOIL_P=0.3 \
  REAL_P=0.4 TEXBANK=texbank.npz REAL2_P=0.3 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.2 HS_P=0.2 MISC_P=0.1 \
  python -m sve_scan rec-train mobilenetv3_large_100.ra_in1k 12 rec-ft

# stage 3: rerun `gallery` on the newer export, then continue stage 2 with the same settings
INIT=rec-ft LR_SCALE=0.25 SIBLINGS=art FRAME_P=0.6 FRAME_SMIN=0.4 HOLO_P=0.2 DEFOCUS_P=0.3 FOIL_P=0.3 \
  REAL_P=0.4 TEXBANK=texbank.npz REAL2_P=0.3 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.2 HS_P=0.2 MISC_P=0.1 \
  python -m sve_scan rec-train mobilenetv3_large_100.ra_in1k 12 rec-ft2

python -m sve_scan rec-export mobilenetv3_large_100.ra_in1k rec-ft2  # rec-ft2.w8.onnx (weights-only int8)
python -m sve_scan rec-hub mobilenetv3_large_100.ra_in1k rec-ft2     # hub correction values
python -m sve_scan index rec-ft2                                      # index/rec-ft2/{jp,en}.* and build.json
```

- Training once from scratch with every bank mixed in regresses (the foil share gets diluted). A new version must
  meet the large model's evaluation targets on each set
- Static int8 (activations quantised too) dropped real-photo top-1 from 91% to 69%, so only weights are quantised
- Recompute the hub values and the index whenever the recogniser or the gallery changes; a stale hub file lets a
  few cards win every uncertain photo. The index step refuses hub values made for another gallery
- A new set: rerun `gallery`, `rec-hub` and `index`; the models need no retraining (about 8% of cards are held out
  of training to keep checking that)
- Stage 3 added a set with a new frame style (GBF) and many new English printings. Continuing stage 2 re-creates
  the class weights from the current gallery, so new cards need no special handling. Against stage 2 on the same
  gallery (each with its own index), top-1 on 136 new Japanese cards from 21 maintainer photos rose from
  124/136 (.912) to 130/136 (.956). The cards were estimated to be at least 40% visible and cropped at their
  SIFT-located corners. This evaluation excludes the store buylist photo with price labels covering the name
  bars. The five single-card photo sets scored 397/429 and 399/429 (two runs of the same recipe scored 392 and
  399).

Train both small candidates on the same gallery and stage 3 augmentation recipe. `rec-distill` uses the trained
large checkpoint as the frozen teacher and starts both small backbones from ImageNet weights. The command
saves the aligned student as `model_rec-s1.pt` and the independent-proxy control as `model_rec-s1-own.pt`.
Pass `--pretrained-backbone` with a local ImageNet backbone state dict for an offline run.

```bash
SIBLINGS=art FRAME_P=0.6 FRAME_SMIN=0.4 HOLO_P=0.2 DEFOCUS_P=0.3 FOIL_P=0.3 \
  REAL_P=0.4 TEXBANK=texbank.npz REAL2_P=0.3 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.2 HS_P=0.2 MISC_P=0.1 \
  python -m sve_scan rec-distill mobilenetv3_large_100.ra_in1k rec-ft2 \
    mobilenetv3_small_100.lamb_in1k rec-s1 --epochs 32 --batch 32 --seed 120611

for tag in rec-s1 rec-s1-own; do
  python -m sve_scan rec-export mobilenetv3_small_100.lamb_in1k "$tag"
  python -m sve_scan rec-hub mobilenetv3_small_100.lamb_in1k "$tag"
  python -m sve_scan index "$tag"
done
```

Use the held-out comparison in [Evaluation](#5-evaluation) for both candidates before selecting the release tag.

### 4. Corner finder

The current model was trained in five stages, each continuing the previous one:

```bash
python -m sve_scan det train det-a 15000 48                                    # synthetic scenes only
python -m sve_scan det-real-build                                              # realdet_pokemon.jsonl
INIT=det-a REAL=realdet_pokemon.jsonl REAL_FRAC=0.3 LR=1e-3 python -m sve_scan det train det-b 4000 48
INIT=det-b REAL=realdet_pokemon.jsonl REAL_FRAC=0.3 LR=1e-3 REAL_P=0.3 TEXBANK=texbank.npz \
  REAL2_P=0.5 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.25 HS_P=0.35 MISC_P=0.15 \
  python -m sve_scan det train det-c 4000 48
DETS=det-c:1.04,det-b python -m sve_scan det-label <rec tag> photos.txt det-label.jsonl   # non-evaluation events
python -m sve_scan det-real-index realdet_deck.jsonl realdet_pokemon.jsonl det-label.jsonl
INIT=det-c REAL=realdet_deck.jsonl REAL_FRAC=0.4 LR=5e-4 REAL_P=0.3 TEXBANK=texbank.npz \
  REAL2_P=0.5 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.25 HS_P=0.35 MISC_P=0.15 \
  python -m sve_scan det train det-d 4000 48
INIT=det-d REAL=realdet_deck.jsonl REAL_FRAC=0.4 LR=5e-4 REAL_P=0.3 TEXBANK=texbank.npz \
  REAL2_P=0.5 REALBANK=realbank.npz PROCBANK=procbank.npz WR_P=0.25 HS_P=0.35 MISC_P=0.15 \
  ZOOM_P=0.12 INSIDE_P=0.3 python -m sve_scan det train det-e 4000 48
python -m sve_scan det export det-e det_det-e.w8.onnx
```

- Stage 3 boxes run about 4% inside the card edge, so labelling grows them by 1.04 (the `:1.04` in `DETS`); stage
  4 learned the exact SIFT-projected corners and is not grown (the published `grow` is 1.0)
- The current deck-photo labels came from the union of three corner finders, one of them a version that was tried
  and not adopted; any detector set can make labels
- With `REC_TAG=<rec tag>` training ends with end-to-end checks on the maintainer's phone saves and bursts
- The best offline corner error is not the best model on the web page; judge a new model by the web deck reader
- Stage 5 adds close-ups (`ZOOM_P`: the card fills 70-160% of the view) and negatives cut from inside a card
  (`INSIDE_P`). Without them, deck photos with a few large cards got small boxes on frames in the card art.
  Twice those shares (0.25 / 0.6) fixed large cards slightly better but lost far small cards in the side-seat
  bursts (found .973 → .753 at threshold 0.35; stage 5 as above: .918)
- Training skips a batch whose input or loss is not finite: close cameras can warp a few pixels to NaN, and
  one NaN batch through the forward pass leaves NaN in the BatchNorm statistics
- The model's four corners are clockwise from an arbitrary start; every client orders them (artifact format)

To export an existing checkpoint for batched deck detection, use a fresh `SVE_SCAN_WORK` containing the
checkpoint as `det_${DET_TAG}.pt`, with `DET_TAG` set to its tag. The export writes `det_${DET_TAG}.fp32.onnx`
and `det_${DET_TAG}.w8.onnx` in the work folder, so a fresh folder keeps the published export untouched:

```bash
python -m sve_scan det export "$DET_TAG" "$SVE_SCAN_WORK/det_${DET_TAG}.w8.onnx" --dynamic-batch
```

The flag makes the first axis of the input and both outputs dynamic. It uses the same per-channel weights-only
int8 quantisation and still accepts a single image from the live camera. Use a new detector version in
`release` for the re-export. The web reader determines batch support from the model's input shape.

### 5. Evaluation

```bash
python -m sve_scan eval-rec rec-ft2 <evaluation folder> ...          # single card: card-level top-1 / top-5
python -m sve_scan deck-label rec-ft2 det-e labels.json deck-rec-ft2   # then eval-deck for deck recall
python -m sve_scan eval-deck deck-rec-ft2
python -m sve_scan eval-det rec-ft2 det.json det-e:global            # corner finder: useful boxes, corner error
```

- Results go to `SVE_SCAN_WORK/eval/`; the same inputs and models give the same results
- Deck recall counts SIFT-confirmed cards, which lean towards easy cards, so it is optimistic
- The web deck reader's end-to-end result is the reference; the Python versions are quick checks during training

### 6. Release files

```bash
python -m sve_scan release "$SCAN_RELEASE_DIR" 1 det-e 1 rec-ft2 --small 1 rec-s1
```

Writes `models/<sha256>.onnx`, `index/<sha256>.*` and `manifest.json` for the publish step. Each index's card data
version comes from its own `build.json`. The release checks that each index was built with its own recogniser.
The web scanner defaults to `rec-s1` and offers `rec-1` in the model settings. For releases that only contain
`rec-1`, the scanner uses that model. Each recogniser downloads its own index for the selected card edition.
Switching models leaves both downloads available for later use or removal.

`sve-publish scan upload "$SCAN_RELEASE_DIR"` validates the release locally. Uploading to `scan/` on R2 requires
the maintainer's approval.
