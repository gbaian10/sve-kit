"""Exercise installed wheel resources and the public reader on synthetic fixtures."""

import sys
from importlib.metadata import PackageNotFoundError, version
from importlib.resources import files
from pathlib import Path
from tempfile import TemporaryDirectory

from sve_carddb.contracts.generate_schema import generate
from sve_carddb.contracts.snapshot import schema
from sve_carddb.core.json import array, canonical, digest, object_value, parse, string
from sve_carddb.export.read_api import INDEX, current_image_keys, download_snapshot
from sve_carddb.export.reader import read_snapshot


def main() -> None:
    """Run under the isolated wheel interpreter, without the checkout on sys.path."""
    fixture = Path(sys.argv[1]).resolve()
    resource = files("sve_carddb.contracts").joinpath("schema/v3/contract.schema.json")
    assert "site-packages" in str(resource)
    assert schema()["$id"] == "urn:sve-kit:snapshot:4.0.0"
    assert generate() == resource.read_bytes()
    for name in ("typer", "pillow", "loguru", "selectolax", "httpx", "pyyaml"):
        try:
            version(name)
        except PackageNotFoundError:
            continue
        raise AssertionError(f"Reader-only installation includes {name}")
    assert not any(
        name == prefix or name.startswith(prefix + ".")
        for name in sys.modules
        for prefix in (
            "sve_carddb.build",
            "sve_carddb.domains",
            "sve_carddb.workflows",
            "sve_carddb.export.transport",
            "sve_carddb.export.preview",
            "sve_carddb.export.project",
            "sve_publish",
        )
    )
    manifest = object_value(parse((fixture / "manifest.json").read_bytes()))
    payloads = {
        string(row["key"]): canonical(
            parse((fixture / "payloads" / Path(string(row["path"])).name).read_bytes())
        )
        for raw in array(manifest["files"])
        for row in (object_value(raw),)
    }
    assert read_snapshot(manifest, payloads)
    current_image_keys(manifest, payloads)
    raw = canonical(manifest)
    hashed = digest(raw)
    manifest_path = "snapshots/manifests/" + hashed[7:] + ".json"
    entry = {
        key: manifest[key]
        for key in (
            "data_version",
            "published_at",
            "format_version",
            "min_reader_version",
            "required_capabilities",
            "engine_support_target",
        )
    } | {"manifest_path": manifest_path, "manifest_sha256": hashed}
    remote = {
        string(row["path"]): payloads[string(row["key"])]
        for row in map(object_value, array(manifest["files"]))
    }
    remote[manifest_path] = raw
    remote[INDEX] = canonical(
        {"index_format": 2, "revision": 1, "current": entry, "previous": None}
    )
    with TemporaryDirectory() as directory:
        snapshot = download_snapshot(
            Path(directory).resolve() / "snapshot", remote.__getitem__
        )
        assert snapshot.manifest_sha256 == hashed
        assert snapshot.tables["card"]
    sys.stdout.write("Installed wheel schemas and public reader passed\n")


if __name__ == "__main__":
    main()
