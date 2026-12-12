"""Public surface auditor package for the Pallas workspace."""

from .cli import main, parse_args, run_audit
from .git_workspace import compute_affected_crates, load_workspace_crates
from .models import (
    DEFAULT_EXPERIMENTAL_CRATES,
    EXIT_OK,
    EXIT_TOOL_ERROR,
    GITHUB_COMMENT_LIMIT,
    SAFE_COMMENT_LIMIT,
    ApiDiff,
    AuditReport,
    AuditToolError,
    CrateInfo,
)
from .report import render_markdown, truncate_markdown
from .rust_api import api_item_key, diff_public_api_lines

__all__ = [
    "ApiDiff",
    "AuditReport",
    "AuditToolError",
    "CrateInfo",
    "DEFAULT_EXPERIMENTAL_CRATES",
    "EXIT_OK",
    "EXIT_TOOL_ERROR",
    "GITHUB_COMMENT_LIMIT",
    "SAFE_COMMENT_LIMIT",
    "api_item_key",
    "compute_affected_crates",
    "diff_public_api_lines",
    "load_workspace_crates",
    "main",
    "parse_args",
    "render_markdown",
    "run_audit",
    "truncate_markdown",
]
