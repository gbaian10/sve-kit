# Card scanner models: model card

What the published card scanner models are, what they were built from, under which terms, and where they fail.
How to rebuild them is in [README.md](README.md); the published file format is in
[docs/schema/scan/artifacts.md](../docs/schema/scan/artifacts.md).

| Published                                             | What it does                                            | Size                             |
| ----------------------------------------------------- | ------------------------------------------------------- | -------------------------------- |
| `det-1` (corner finder)                               | Finds the four corners of every card in a 256×256 view  | 1.1 MB (weights-only int8 ONNX)  |
| `rec-1` (recogniser)                                  | Turns a straightened card into a 256-dimensional vector | 4.7 MB (weights-only int8 ONNX)  |
| `rec-s1` (small recogniser)                           | Turns a straightened card into a 256-dimensional vector | 1.90 MB (weights-only int8 ONNX) |
| Card index (per model, edition and card data version) | One vector and hub correction per printing face         | jp 3.40 MiB, en 3.32 MiB         |

## Licensing and provenance

- **Code**: the project's own code and documentation under `scan/` are Apache-2.0; official and other
  third-party material stays excluded as described in [LICENSING.md](../LICENSING.md)
- **Weights and card index**: not licensed by the project. They are computed from official card images and, like
  snapshots and card images, do not acquire the license of the program that made them (see LICENSING.md). They
  are published for the web app only, the same way as the card images
- **Base weights**: the models start from timm ImageNet-1k weights released under Apache-2.0. The published
  weights are derived from them. The upstream Apache-2.0 terms and notices still apply to those components;
  this provenance note records the source and does not replace the notices a release must carry

| Model    | Base weights                                                                                          | License    | Pretraining data |
| -------- | ----------------------------------------------------------------------------------------------------- | ---------- | ---------------- |
| `rec-1`  | [`timm/mobilenetv3_large_100.ra_in1k`](https://huggingface.co/timm/mobilenetv3_large_100.ra_in1k)     | Apache-2.0 | ImageNet-1k      |
| `rec-s1` | [`timm/mobilenetv3_small_100.lamb_in1k`](https://huggingface.co/timm/mobilenetv3_small_100.lamb_in1k) | Apache-2.0 | ImageNet-1k      |
| `det-1`  | [`timm/mobilenetv3_small_100.lamb_in1k`](https://huggingface.co/timm/mobilenetv3_small_100.lamb_in1k) | Apache-2.0 | ImageNet-1k      |

### Training data

| Data                                                                                                     | Used for                                                        | Terms                                            | Distributed                               |
| -------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------ | ----------------------------------------- |
| Official card images (`card_l` of a public export)                                                       | All models (synthetic scenes and queries), the card index       | Official content, outside the project's licenses | As card images, by the web app            |
| [Poly Haven](https://polyhaven.com/) table textures and indoor panoramas                                 | Corner finder backgrounds                                       | CC0                                              | No (fetched by `fetch-bg`, `fetch-rooms`) |
| [`antokun/pokemon-card-segmentation`](https://huggingface.co/datasets/antokun/pokemon-card-segmentation) | Corner finder, real photos of cards                             | CC0-1.0                                          | No                                        |
| Second-hand marketplace listing photos                                                                   | Foil texture layers (recogniser and corner finder augmentation) | Not ours; private                                | No; only the code that builds the layers  |
| Players' social media posts (deck photos)                                                                | Sleeve glare layers; corner labels for the corner finder        | Not ours; private                                | No; only the code                         |
| The maintainer's own phone photos                                                                        | Evaluation only                                                 | —                                                | No                                        |

Deck photos from the held-out events in `sve_scan/splits.py` never feed training, labels or texture layers.

## Intended use

- Identifying Shadowverse: EVOLVE cards in photos in the `web` scanner: one card aimed at by the camera, or
  every card of a laid-out deck photo
- The answer is a candidate list for the user to confirm; it is not a ruling on which card a physical card is

Out of scope: other card games, card grading or condition, telling printings apart that share the same official
image.

## In the web client

The models run in `web` (`src/domain/scan/`, `src/pages/scan/`); the Python code here only evaluates them.

1. **Corner finder**: around the aiming frame, or on overlapping tiles of a deck photo; each card is straightened
   to 224×312. The deck reader can send up to eight tiles per inference to a model exported with a dynamic
   batch dimension; such a re-export keeps the checkpoint's weights and weights-only int8 recipe. The live
   camera sends a single image per inference
2. **Recogniser**: one vector for the card upright and one turned 180°. The deck reader also reads a card that
   looks like it lies on its side turned a quarter, and takes that reading only when its similarity is at
   least 0.02 higher
3. **Card index search**: an int8 dot product with every row, computed with WebAssembly SIMD (`dots.wat`; plain
   JavaScript where the browser lacks SIMD). Score = similarity − `hubWeight` × hub; a card counts as recognised
   when its similarity reaches `accept` and it leads the next card by `margin` (artifact format)
4. **Printing check**: the recogniser treats every printing of one art as one card, and the client shows the
   plain printing by default, the one with a plain numeric card number such as `BP01-001`. The deck reader
   and live camera align the crop to each printing's official small image using the contrast-normalised
   illustration at 60 × 84. The FFT and frequency-domain multiplication use WebAssembly SIMD
   (`finish-fft.wat`), with plain JavaScript as a fallback. The search tries both upright and upside-down
   views over a range of scales and offsets. After resampling the crop into the reference frame, the check
   measures hue after a gray-world white balance in the six frame regions, using regions where the reference
   hues differ by more than 25°. For deck photos, when a compared name-bar segment extends past the crop in
   any printing's alignment, the reader projects out-of-crop samples in the compared regions back into the
   photo through the detected quadrilateral. It uses the crop's white balance and drops a region from the
   comparison when less than half its pixels are available for any printing. Another printing must lead the
   plain one by at least 10°. The live camera reuses the alignment for up to three frames and smooths the
   scores over frames.

## Evaluation

The real photos in this section are held out (never used in training). Card level: different printings of the
same card count as the same answer. A store buylist photo with price labels covering the name bars was
excluded from the new-card and printing evaluations.

| Set                                                                                                                                       | Metric                                                                                   | Result                         |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | ------------------------------ |
| Marketplace listing photos, three sets (206, 44, 40)                                                                                      | Recogniser top-1 (centre crop)                                                           | .951, 1.0, .875                |
| Foil cards (100)                                                                                                                          | Recogniser top-1 (centre crop)                                                           | .920                           |
| Video frames (39)                                                                                                                         | Recogniser top-1 (centre crop)                                                           | .821                           |
| Maintainer's photos of new Japanese cards (21 photos; 136 cards with an estimated 40% or more visible, cut at their SIFT-located corners) | Recogniser top-1: exact corners; each corner moved up to 4% of the card width and height | 130/136 (.956); 129/136 (.949) |
| Deck photos of 6 held-out events (35 photos, 894 SIFT-confirmed cards)                                                                    | Named right; accepted (of those, wrong)                                                  | 861 (.963); 825 (2)            |
| Synthetic deck photo, 12 large cards in 2 rows                                                                                            | Cards found                                                                              | 12/12, no false boxes          |
| Maintainer's single-card phone saves (63), before the last recogniser stage                                                               | Card named right                                                                         | .857                           |
| Side-seat bursts, cards in view (86 frames, 146 cards)                                                                                    | Cards found at threshold 0.35                                                            | .918                           |

Two trainings with the same recipe got 392 and 399 of the 429 single-card photos, 7 apart; the published
`rec-1` is the 399 run. The new-card photos
show cards spread on a table, partly overlapping; the corner finder does not box those well (see
"Limitations"), so the cards are cut where SIFT matching against the official image puts them. The visible share
is estimated as the area of the SIFT matches' convex hull over the card's area.

Synthetic queries made from official images (nine degraded copies per printing) serve as a regression check.
The recogniser was trained on most of these images, so they are not a held-out test. Top-1: new Japanese
printings (CP05, SCS02 and new PR cards; 3,519 queries) .905, new English printings (5,121 queries) .919, and a
sample of 400 older Japanese printings held out in the previous training stage (3,600 queries) .918; most of
those 400 are on the training side of the last stage's split.

The deck numbers count SIFT-confirmed cards, which lean towards easy cards, and cards the corner finder missed
are not in the denominator, so they are optimistic. The 894 cards are the union of the SIFT-confirmed cards
from three runs (this model, the previous stage and the other training with the same recipe; boxes whose
confirmed cards disagreed are dropped), so every model is scored on the same cards; a single `eval-deck` run
uses only its own confirmed cards as the denominator. The web client's deck reader is the end-to-end reference.

### Small recogniser `rec-s1`

`rec-s1` uses MobileNetV3-Small with a 256-dimensional L2-normalised projection. Its ImageNet-initialised
backbone trains for 32 epochs on the same official card images, training split and augmentations as `rec-1`'s
last stage. The maintainer's photos are used for evaluation only.

The frozen MobileNetV3-Large teacher supplies embeddings and class similarity scores. The student learns with
CosFace against fixed teacher gallery embeddings, matches the teacher's score distribution and aligns each
augmented crop's embedding to the teacher's. A control uses independently trained proxies and the teacher's
score distribution. The aligned student uses its own int8 ONNX gallery embeddings and its own hub corrections
for each edition. It has 74% fewer convolution and linear multiply-accumulates than `rec-1`.

The pipeline's aligned student reproduced the research top-1 and gate counts on the 429 single-card photos and
the fixed deck set of the 6 held-out events. The independent-proxy control scored 375/429 and 852/894 top-1 on
those sets. The deck rows below replay one frozen `det-1` pass and divide by every labelled card, so `rec-1`
reads 862 there against 861 from the `deck-label` flow in the table above.

The maintainer took the 21 first-wave CP05 deck photos (318 labelled card instances) and the separate
second-wave photo (20 labelled card instances). For both sets, SIFT matches to official Japanese card images
provide the reference card IDs and corners. Both sets were used only for evaluation and never entered training.
The new-card evaluation above uses reference-corner crops of the 136 first-wave cards estimated to be at least
40% visible.

| Held-out set or measurement                                        | `rec-1` | `rec-s1` |
| ------------------------------------------------------------------ | ------- | -------- |
| Single-card photos, top-1 (429)                                    | 399/429 | 402/429  |
| Single-card photos, correct among accepted                         | 387/390 | 389/392  |
| Deck photos of the 6 held-out events, top-1                        | 862/894 | 869/894  |
| CP05 deck photos (21 photos), top-1                                | 118/318 | 115/318  |
| CP05 second wave (1 photo), top-1                                  | 8/20    | 5/20     |
| Stored burst crops read directly, top-1                            | 17/86   | 2/86     |
| WebGPU inference per crop on the maintainer's phone (research run) | ~10 ms  | ~6.6 ms  |

The CP05 second wave and direct recognition of saved burst crops are known weaker cases for the small model.
For burst photos, locating and straightening the card before recognition gave better results than reading
those stored crops directly. Both recognisers are included in the release so the app can offer the large model
for these cases.

### Printing check

The offline comparison used 476 crops from the maintainer's photos and public unboxing photos, labelled
by reading each card's name bar. The photos were used for evaluation only. Correct printing counts went
from 355/476 with fixed frame regions to 417/476 with illustration alignment. Plain improved from
224/258 to 233/258, GBF from 86/144 to 123/144, and SL from 45/74 to 61/74.

In a Chrome replay of the web deck reader's captures from 93 photos, sampling the photo past the crop
improved the printing count from 406/466 to 410/466 (5 corrected, 1 regressed). The maintainer's photos
were used only for evaluation. A compared name bar extended past the crop on 193/888 cards with printing
scores. Checking for any of the six compared regions instead triggered on 610/888 cards and produced the
same labelled results.

The official-image regression used each printing's large image as the crop for 2,448 printings in
same-art groups with distinct reference frames. The aligned run uses the 60 × 84 search against each
printing's own reference and includes a scale of 1.0. The degraded crops had colour casts, blur and
JPEG compression. The shifted crops also simulated offset or loose detections. The evaluation accepts
plain and premium (P) interchangeably and reports the counts by the labelled printing.

| Labelled printing | Clean, fixed → aligned | Degraded, fixed → aligned | Shifted, fixed → aligned |
| ----------------- | ---------------------- | ------------------------- | ------------------------ |
| Plain             | 1111/1116 → 1113/1116  | 1110/1116 → 1110/1116     | 1082/1116 → 1109/1116    |
| GBF               | 78/78 → 78/78          | 78/78 → 78/78             | 78/78 → 78/78            |
| SL                | 815/831 → 824/831      | 819/831 → 825/831         | 801/831 → 818/831        |
| Premium (P)       | 91/96 → 90/96          | 91/96 → 91/96             | 88/96 → 91/96            |
| Other             | 257/327 → 261/327      | 251/327 → 261/327         | 212/327 → 254/327        |

## Limitations

- **Same image, different printing**. The frame check can distinguish plain, SL and GBF printings when
  their official small images show different frame hues. Printings with identical frames, including
  many premium (P) cards, default to the plain printing. Glare, colour casts and crops that obscure
  the illustration or frame make this check less reliable. The plain printing is also shown when
  the closest alternative leads it by less than 10°.
- **Small, far cards**: from a side seat, cards far away in the frame are found less often than with the
  previous corner finder (.918 against .973), in exchange for no false boxes on large cards
- **One row or a single card filling a deck photo**: the deck reader's largest tile is the photo's short side, so
  a card taller than that is cut at every scale and missed. A reader change, not yet in the web reader: in an
  offline test of the Python twin, an extra pass over the whole photo (padded to a square) found 48 of 53 cards
  of synthetic one-row layouts instead of 25
- **Layouts**: shingled or stacked cards, upright magnetic card displays and large logos on playmats are boxed
  wrongly or missed. In the maintainer's photos of the newest set, overlapping GBF-frame cards got boxes on the
  art window only
- **Glare and blur**: heavy sleeve glare, strong blur and very oblique shots lower the recogniser's confidence;
  the scanner then shows candidates instead of an answer
- **New cards**: cards added to the card data after the index was built are not recognised until the index is
  rebuilt (usually without retraining; see README, "Common tasks"). Of the cards added in the last training stage
  (see README, "Recogniser"), the new Japanese cards were checked on synthetic queries and the maintainer's 21
  photos, and the new English cards on synthetic queries only. The Leader card CP05-LD09 (sparkle finish)
  appears twice in those photos: the correct card ranked first in one crop but failed the offline acceptance
  check, and another Leader ranked first in the other (about 31% visible)
- **Held-out split**: about 8% of cards are held out of training, drawn from the gallery of each training run.
  The last stage ran on a larger gallery than the stages before it, so some of its held-out cards were trained
  on earlier and its synthetic held-out numbers are not a clean test. The real-photo sets never feed training
  and are unaffected
