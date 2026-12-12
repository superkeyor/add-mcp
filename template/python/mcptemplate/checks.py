"""mcptemplate's own (engine) doctor checks and fixes; mcpkit adds MCP registration and runs mcptemplate doctor,
setup, uninstall and update."""
import platform

from . import __version__
from ._mcpkit.doctor import INFO, Check, Tool
from ._mcpkit.launch import launcher


def checks(scope=None):
    """The tool's own checks: what it needs to work, each with the user's next step."""
    return [Check("mcptemplate", INFO, f"{__version__} ({platform.system()}/{platform.machine()})")]


def tool():
    """What mcpkit runs the shared commands for."""
    return Tool("mcptemplate", launcher("mcptemplate"), checks, package="mcptemplate", version=__version__)
