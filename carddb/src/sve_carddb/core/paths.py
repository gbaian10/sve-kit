"""Relative-path validation and crash-safe directory publication primitives."""

import ctypes
import os
from pathlib import Path, PurePosixPath

_FORBIDDEN_SEGMENTS = frozenset({"", ".", ".."})
_AT_FDCWD = -100
_RENAME_NOREPLACE = 1


class UnsafePathError(ValueError):
    """A path built from remote input would leave the data root."""


def relpath(*segments: str) -> PurePosixPath:
    """Join segments taken from remote input into a path relative to the data root.

    Each segment must be a single path component: no separators, no `.` or `..`,
    no NUL. Other characters, including spaces and `Ⓢ`, are kept as-is.
    """
    for segment in segments:
        if (
            segment in _FORBIDDEN_SEGMENTS
            or "/" in segment
            or "\\" in segment
            or "\0" in segment
        ):
            msg = f"unsafe path segment: {segment!r}"
            raise UnsafePathError(msg)
    return PurePosixPath(*segments)


def fsync_dir(path: Path) -> None:
    """Persist directory entries before relying on a rename or link."""
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def rename_no_replace(source: Path, destination: Path) -> None:
    """Atomically rename, failing instead of replacing an existing destination."""
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = (
        ctypes.c_int,
        ctypes.c_char_p,
        ctypes.c_int,
        ctypes.c_char_p,
        ctypes.c_uint,
    )
    rename.restype = ctypes.c_int
    if rename(
        _AT_FDCWD,
        os.fsencode(source),
        _AT_FDCWD,
        os.fsencode(destination),
        _RENAME_NOREPLACE,
    ):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), destination)
