"""Redacted error types shared by snapshot reading layers."""


class ExportError(ValueError):
    """A redacted local contract or publication error safe for operator logs."""


class UnsupportedSnapshotError(ExportError):
    """The reader cannot handle the snapshot format or its requirements."""


class SnapshotFileError(ExportError):
    """A required file is missing, inaccessible, or fails byte integrity checks."""


class SnapshotValidationError(ExportError):
    """Snapshot metadata or content violates the public contract."""
