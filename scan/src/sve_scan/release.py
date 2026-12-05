"""Release folder for the publish step: models and index files under their content hash, plus manifest.json
(docs/schema/scan/artifacts.md). Upload is a separate, approved step; nothing here talks to the network.

usage: python -m sve_scan release <out dir> <det version> <det tag> <rec version> <rec tag>
         [--small VERSION TAG]
  det model: SVE_SCAN_WORK/det_<det tag>.w8.onnx; rec model: SVE_SCAN_WORK/<rec tag>.w8.onnx;
  indexes: SVE_SCAN_WORK/index/<rec tag>/{jp,en}.*; their card data version from that folder's build.json
"""

import argparse
import json
from pathlib import Path

from sve_scan import artifacts, paths


def _recogniser(work: Path, rec_v: int, rec_tag: str) -> artifacts.RecRelease:
    folder = work / "index" / rec_tag
    build = json.loads((folder / "build.json").read_text())
    rec_path = work / f"{rec_tag}.w8.onnx"
    if build["rec_sha256"] != artifacts.sha256(rec_path):
        raise SystemExit(f"the index in {folder} was built with another {rec_path.name}: rerun the index step")
    # only the editions this build made: files lying in the folder are not evidence of anything
    indexes = {ed: (folder, ed, build["data_version"]) for ed in build["editions"]}
    return artifacts.RecRelease(rec_v, rec_path, indexes)


def run(
    out: Path,
    det_v: int,
    det_tag: str,
    rec_v: int,
    rec_tag: str,
    work: Path,
    *,
    small: tuple[int, str] | None = None,
) -> artifacts.Json:
    """Release each recogniser with the indexes and card data version named in its build record."""
    rec = _recogniser(work, rec_v, rec_tag)
    small_rec = _recogniser(work, *small) if small is not None else None
    return artifacts.release(
        out, (det_v, work / f"det_{det_tag}.w8.onnx"), (rec.version, rec.model), rec.indexes, small=small_rec
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Write the hashed scan artifacts and manifest.")
    parser.add_argument("out", type=Path)
    parser.add_argument("det_version", type=int)
    parser.add_argument("det_tag")
    parser.add_argument("rec_version", type=int)
    parser.add_argument("rec_tag")
    parser.add_argument("--small", nargs=2, metavar=("VERSION", "TAG"), help="include the small model and its indexes")
    args = parser.parse_args()
    small = None
    if args.small is not None:
        version, tag = args.small
        try:
            small = (int(version), tag)
        except ValueError:
            parser.error("--small VERSION must be an integer")
    print(
        json.dumps(
            run(args.out, args.det_version, args.det_tag, args.rec_version, args.rec_tag, paths.work(), small=small),
            indent=1,
        )
    )


if __name__ == "__main__":
    main()
