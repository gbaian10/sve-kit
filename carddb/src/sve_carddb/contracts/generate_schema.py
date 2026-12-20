"""Expand declarative columns into the public, self-contained JSON Schema."""

import json
from importlib.resources import files
from pathlib import Path

from pydantic import JsonValue

from sve_carddb.contracts.profiles import (
    DEPENDENCY_PROFILES,
    LEADER_PORTRAITS,
    MEDIA,
    PROFILES,
    PROGRAMS,
    Profile,
    profile,
)
from sve_carddb.contracts.program_schema import definitions as program_definitions
from sve_carddb.contracts.schema_patterns import patterns
from sve_carddb.core.json import array, object_value, parse, string


def _ref(name: str) -> dict[str, JsonValue]:
    return {"$ref": "#/$defs/" + name}


def _patterns(value: JsonValue) -> None:
    if isinstance(value, dict):
        if isinstance(value.get("pattern"), dict):
            name = string(object_value(value["pattern"])["use"])
            value["pattern"] = patterns()[name]
        for item in value.values():
            _patterns(item)
    elif isinstance(value, list):
        for item in value:
            _patterns(item)


def _object(properties: dict[str, JsonValue]) -> dict[str, JsonValue]:
    return {
        "type": "object",
        "properties": properties,
        "required": list(properties),
        "additionalProperties": False,
    }


def _fields(name: str, tuples: dict[str, JsonValue]) -> dict[str, JsonValue]:
    result: dict[str, JsonValue] = {}
    for column, raw in object_value(object_value(tuples[name])["fields"]).items():
        field = object_value(raw)
        if "from" in field:
            # References point only to earlier logical tuples, never payload types.
            parent = object_value(tuples[string(field["from"])])
            field = object_value(object_value(parent["fields"])[column])
            if "from" in field:
                raise ValueError("Tuple field inheritance must have one level")
        result[column] = field
    return result


def _tuple(name: str, tuples: dict[str, JsonValue]) -> dict[str, JsonValue]:
    fields = _fields(name, tuples)
    result: dict[str, JsonValue] = {
        "type": "array",
        "prefixItems": [object_value(field)["schema"] for field in fields.values()],
        "items": False,
        "minItems": len(fields),
        "maxItems": len(fields),
        "x-columns": list(fields),
        "x-types": [object_value(field)["descriptor"] for field in fields.values()],
    }
    return result | object_value(object_value(tuples[name])["constraints"])


def _fragment(table: str, partition: str, name: str) -> dict[str, JsonValue]:
    return {
        "type": "array",
        "prefixItems": [
            _ref("FragmentOwner"),
            {"const": partition},
            _ref("ID"),
            (
                _ref("Base")
                if table in {"printing", "face_revision"} and partition == "detail"
                else {"type": "null"}
            ),
            {"type": "array", "items": _ref(name)},
        ],
        "minItems": 5,
        "maxItems": 5,
        "items": False,
    }


def _changes(
    category: str, tables: list[str], tuples: dict[str, JsonValue]
) -> dict[str, JsonValue]:
    branches: list[JsonValue] = []
    for table in tables:
        fields = _fields(table, tuples)
        constraints = object_value(object_value(tuples[table])["constraints"])
        keys = array(constraints["x-primary-key"])
        changed_fields: dict[str, JsonValue] = {
            "type": "array",
            "items": {"enum": list(fields)},
        }
        changed_fields.update(
            {"minItems": 1, "uniqueItems": True}
            if category == "modified"
            else {"maxItems": 0}
        )
        branches.append(
            _object(
                {
                    "entity": {"const": table},
                    "key": _object(
                        {
                            string(key): object_value(fields[string(key)])["schema"]
                            for key in keys
                        }
                    ),
                    "changed_fields": changed_fields,
                    "reason": _ref("Text"),
                }
            )
        )
    return {"type": "array", "items": {"oneOf": branches}}


def _program_dependencies(source: dict[str, JsonValue], selected: Profile) -> None:
    envelope = object_value(source["envelope"])
    envelope["$id"] = f"urn:sve-kit:snapshot:{selected.version}"
    envelope["$comment"] = (
        "4.2 program dependencies and Trigger icons with 4.1 data containers."
    )
    definitions = object_value(source["definitions"])
    manifest = object_value(object_value(definitions["Manifest"])["properties"])
    programs = object_value(definitions["Programs"])
    properties = object_value(programs["properties"])
    version: dict[str, JsonValue] = {"const": selected.version}
    manifest["format_version"] = version
    manifest["required_capabilities"] = {
        "const": list[JsonValue](selected.capabilities)
    }
    properties["format_version"] = {"const": selected.payload_version("programs")}
    properties["printings"] = {
        "type": "object",
        "propertyNames": _ref("ID"),
        "additionalProperties": _object(
            {
                "representative": _ref("ID"),
                "tokens": {
                    "type": "array",
                    "items": _ref("ID"),
                    "uniqueItems": True,
                },
            }
        ),
    }
    properties["trigger_icons"] = {
        "type": "object",
        "propertyNames": {"pattern": "^p:[0-9a-f]{32}$"},
        "additionalProperties": {
            "type": "object",
            "minProperties": 1,
            "propertyNames": {"pattern": "^f:[0-9a-f]{32}$"},
            "additionalProperties": {
                "enum": ["critical", "draw", "stand", "heal", "none"],
            },
        },
    }
    programs["required"] = [*array(programs["required"]), "printings", "trigger_icons"]


def _leader_portraits(source: dict[str, JsonValue]) -> None:
    envelope = object_value(source["envelope"])
    envelope["$comment"] = (
        "4.3 leader portraits in the manifest, with unchanged 4.2 payloads."
    )
    manifest = object_value(object_value(source["definitions"])["Manifest"])
    center: dict[str, JsonValue] = {"type": "integer", "minimum": 0, "maximum": 999999}
    radius: dict[str, JsonValue] = {"type": "integer", "minimum": 1, "maximum": 1000000}
    object_value(manifest["properties"])["leader_portraits"] = {
        "type": "object",
        "propertyNames": _ref("ID"),
        "additionalProperties": {
            "type": "object",
            "minProperties": 1,
            "propertyNames": _ref("ID"),
            "additionalProperties": _object(
                {
                    "x_ppm": center,
                    "y_ppm": center,
                    "radius_x_ppm": radius,
                    "radius_y_ppm": radius,
                    "head_percent": {"type": "integer", "minimum": 1, "maximum": 100},
                }
            ),
        },
    }
    array(manifest["required"]).append("leader_portraits")


def generate(format_version: str = MEDIA) -> bytes:
    """Regenerate from wire sources and the checkout's authoritative DSL schemas."""
    selected = profile(format_version)
    directory = files("sve_carddb.contracts").joinpath("schema")
    source = object_value(parse(directory.joinpath("v3/source.json").read_bytes()))
    if format_version != MEDIA:
        overrides = object_value(
            parse(
                directory.joinpath(
                    profile(PROGRAMS).resource + "/source.json"
                ).read_bytes()
            )
        )
        for section in ("envelope", "definitions"):
            source[section] = object_value(source[section]) | object_value(
                overrides[section]
            )
    if format_version in DEPENDENCY_PROFILES:
        _program_dependencies(source, selected)
    if format_version == LEADER_PORTRAITS:
        _leader_portraits(source)
    _patterns(source)
    definitions = object_value(source["definitions"])
    if format_version != MEDIA:
        extra = program_definitions()
        definitions.update(extra)
        source["order"] = [*array(source["order"]), *sorted(extra)]
    tuples = object_value(source["tuples"])
    for name in tuples:
        definitions[name] = _tuple(name, tuples)
    types: dict[str, JsonValue] = {}
    for raw in array(source["nested"]):
        name = string(raw)
        row = object_value(definitions[name])
        types[name] = {"const": {"columns": row["x-columns"], "items": row["x-types"]}}
    definitions["Types"] = {
        "type": "object",
        "properties": types,
        "additionalProperties": False,
    }
    fragments = object_value(source["fragments"])
    for table, parts in fragments.items():
        for partition, raw in object_value(parts).items():
            name = string(raw)
            definitions[name + "_fragment"] = _fragment(table, partition, name)
    change = object_value(definitions["Changes"])
    properties = object_value(change["properties"])
    change["properties"] = {
        key: (
            _changes(key, list(fragments), tuples)
            if key in {"added", "modified", "retired"}
            else properties[key]
        )
        for key in map(string, array(change["required"]))
    }
    envelope = object_value(source["envelope"])
    result = {key: value for key, value in envelope.items() if key != "oneOf"} | {
        "$defs": {
            string(name): definitions[string(name)] for name in array(source["order"])
        },
        "oneOf": envelope["oneOf"],
    }
    return (json.dumps(result, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def main() -> None:
    """Replace the checked-in resource when run in a source checkout."""
    for item in PROFILES:
        Path(__file__).parent.joinpath(
            "schema/" + item.resource + "/contract.schema.json"
        ).write_bytes(generate(item.version))


if __name__ == "__main__":
    main()
