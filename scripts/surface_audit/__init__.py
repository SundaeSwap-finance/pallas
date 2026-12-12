"""Public surface auditor package for the Pallas workspace."""

from .cli import main, parse_args, run_audit
from .contracts import cfg_test_line_ranges, detect_wire_findings, diff_cargo_manifests, diff_crate_manifest, diff_root_manifest, match_wire_category
from .git_workspace import compute_affected_crates, load_workspace_crates
from .models import (
    DEFAULT_EXPERIMENTAL_CRATES,
    EXIT_OK,
    EXIT_POLICY_FAILURE,
    EXIT_TOOL_ERROR,
    GITHUB_COMMENT_LIMIT,
    SAFE_COMMENT_LIMIT,
    ApiDiff,
    AuditReport,
    AuditToolError,
    CargoFinding,
    CrateInfo,
    PrBodyCheck,
    WireFinding,
)
from .report import render_markdown, truncate_markdown, validate_pr_body
from .rust_api import api_item_key, diff_public_api_lines

__all__ = [
    "ApiDiff",
    "AuditReport",
    "AuditToolError",
    "CargoFinding",
    "CrateInfo",
    "DEFAULT_EXPERIMENTAL_CRATES",
    "EXIT_OK",
    "EXIT_POLICY_FAILURE",
    "EXIT_TOOL_ERROR",
    "GITHUB_COMMENT_LIMIT",
    "PrBodyCheck",
    "SAFE_COMMENT_LIMIT",
    "WireFinding",
    "api_item_key",
    "cfg_test_line_ranges",
    "compute_affected_crates",
    "detect_wire_findings",
    "diff_cargo_manifests",
    "diff_crate_manifest",
    "diff_public_api_lines",
    "diff_root_manifest",
    "load_workspace_crates",
    "main",
    "match_wire_category",
    "parse_args",
    "render_markdown",
    "run_audit",
    "truncate_markdown",
    "validate_pr_body",
]
