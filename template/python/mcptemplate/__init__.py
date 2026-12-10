"""SUMMARY."""

from importlib.metadata import PackageNotFoundError, version

try:
    __version__ = version("mcptemplate")
except PackageNotFoundError:
    __version__ = "0"


class ToolError(Exception):
    """A problem to show to the user as is."""
