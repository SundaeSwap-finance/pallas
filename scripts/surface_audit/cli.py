"""Audit orchestration and CLI entry point."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import sys

from .contracts import detect_wire_findings, diff_cargo_manifests
from .git_workspace import (
    checkout_worktrees,
    compute_affected_crates,
    git_merge_base,
    git_repo_root,
    git_rev_parse,
    git_touched_files,
    load_workspace_crates,
    resolve_default_base,
)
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
)
from .report import render_markdown, truncate_markdown, validate_pr_body
from .rust_api import audit_crate_api, detect_nightly_toolchain


def run_audit(
    *,
    repo_root: Path,
    base_ref: str,
    head_ref: str = "HEAD",
    working_tree: bool = False,
    no_rustdoc: bool = False,
    direct_only: bool = False,
    toolchain: str | None = None,
    experimental_crates: frozenset[str] = DEFAULT_EXPERIMENTAL_CRATES,
    pr_body: str | None = None,
    target_dir: Path | None = None,
) -> AuditReport:
    head_sha = git_rev_parse(repo_root, head_ref)
    merge_base = git_merge_base(repo_root, base_ref, head_sha)
    head_manifest_rev = None if working_tree else head_sha

    touched_files = git_touched_files(repo_root, merge_base, head_sha, working_tree=working_tree)
    base_crates = load_workspace_crates(repo_root, merge_base)
    head_crates = load_workspace_crates(repo_root, head_manifest_rev)

    cargo_findings = diff_cargo_manifests(repo_root, merge_base, head_manifest_rev, touched_files, base_crates, head_crates)
    wire_findings = detect_wire_findings(repo_root, merge_base, head_sha, touched_files, working_tree=working_tree)
    audited_crates = compute_affected_crates(touched_files, base_crates, head_crates, cargo_findings, direct_only=direct_only)

    stable_def: dict[str, ApiDiff] = {}
    stable_feat: dict[str, ApiDiff] = {}
    exp_def: dict[str, ApiDiff] = {}
    exp_feat: dict[str, ApiDiff] = {}
    resolved_toolchain: str | None = None

    if not no_rustdoc and audited_crates:
        resolved_toolchain = detect_nightly_toolchain(repo_root, toolchain)
        shared_target = target_dir or (repo_root / "target" / "surface-audit")
        # Separate base/head target dirs prevent identical crate versions from colliding in rustdoc caches.
        base_target, head_target = shared_target / "base", shared_target / "head"
        base_target.mkdir(parents=True, exist_ok=True)
        head_target.mkdir(parents=True, exist_ok=True)

        with checkout_worktrees(repo_root, shared_target, merge_base, head_sha, working_tree=working_tree) as (base_wt, head_wt):
            for crate in audited_crates:
                def_diff, feat_diff = audit_crate_api(
                    crate,
                    base_wt=base_wt,
                    head_wt=head_wt,
                    base_target=base_target,
                    head_target=head_target,
                    base_info=base_crates.get(crate),
                    head_info=head_crates.get(crate),
                    toolchain=resolved_toolchain,
                )
                if crate in experimental_crates:
                    exp_def[crate], exp_feat[crate] = def_diff, feat_diff
                else:
                    stable_def[crate], stable_feat[crate] = def_diff, feat_diff

    report = AuditReport(
        base_ref=base_ref,
        head_ref=head_ref,
        merge_base=merge_base,
        head_sha=head_sha,
        working_tree=working_tree,
        rustdoc_enabled=not no_rustdoc,
        toolchain=resolved_toolchain,
        touched_files=touched_files,
        audited_crates=audited_crates,
        stable_default_api=stable_def,
        stable_feature_api=stable_feat,
        experimental_default_api=exp_def,
        experimental_feature_api=exp_feat,
        wire_findings=wire_findings,
        cargo_findings=cargo_findings,
    )
    if pr_body is not None:
        report.pr_body_check = validate_pr_body(pr_body, surface_changed=report.has_any_surface_change)
    return report


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="surface-audit",
        description="Audit public Rust API, wire/CBOR, and Cargo contract surface changes for Pallas.",
    )
    parser.add_argument("--base", help="Base git ref/SHA to diff via merge-base (default: upstream/main, origin/main, or main).")
    parser.add_argument("--head", default="HEAD", help="Head git ref/SHA to audit (default: HEAD).")
    parser.add_argument("--working-tree", action="store_true", help="Include uncommitted working tree edits.")
    parser.add_argument("--no-rustdoc", action="store_true", help="Skip cargo-public-api (fast wire + Cargo + PR-body check only).")
    parser.add_argument("--direct-only", action="store_true", help="Audit only directly touched crates (skip reverse-dependencies).")
    parser.add_argument("--toolchain", help="Rust nightly toolchain for cargo-public-api (e.g. nightly-2026-05-25).")
    parser.add_argument(
        "--experimental-crates",
        default=",".join(sorted(DEFAULT_EXPERIMENTAL_CRATES)),
        help="Comma-separated experimental crates separated into Bucket 2b (default: pallas-network2).",
    )
    parser.add_argument("--target-dir", type=Path, help="Shared CARGO_TARGET_DIR for rustdoc JSON builds.")
    parser.add_argument("--pr-body-file", type=Path, help="File containing the PR description markdown to validate.")
    parser.add_argument("--strict", action="store_true", help="Exit 1 when PR justification is missing (or SURFACE_AUDIT_STRICT=1).")
    parser.add_argument("--markdown-out", type=Path, help="Write full Markdown report to this file.")
    parser.add_argument("--comment-out", type=Path, help=f"Write comment-safe Markdown (< {GITHUB_COMMENT_LIMIT} chars) to this file.")
    parser.add_argument("--json-out", type=Path, help="Write machine-readable JSON report to this file.")
    parser.add_argument("--quiet", action="store_true", help="Suppress Markdown output on stdout.")
    return parser.parse_args(argv)


def _write_out(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        repo_root = git_repo_root(Path.cwd())
        base_ref = args.base or resolve_default_base(repo_root)
        experimental = frozenset(c.strip() for c in args.experimental_crates.split(",") if c.strip())
        pr_body = args.pr_body_file.read_text(encoding="utf-8") if args.pr_body_file is not None else None

        report = run_audit(
            repo_root=repo_root,
            base_ref=base_ref,
            head_ref=args.head,
            working_tree=args.working_tree,
            no_rustdoc=args.no_rustdoc,
            direct_only=args.direct_only,
            toolchain=args.toolchain,
            experimental_crates=experimental,
            pr_body=pr_body,
            target_dir=args.target_dir,
        )

        full_md = render_markdown(report)
        if args.markdown_out is not None:
            _write_out(args.markdown_out, full_md)
        if args.comment_out is not None:
            _write_out(args.comment_out, truncate_markdown(full_md, max_chars=SAFE_COMMENT_LIMIT, base_ref=base_ref))
        if args.json_out is not None:
            _write_out(args.json_out, json.dumps(report.to_dict(), indent=2) + "\n")
        if not args.quiet:
            sys.stdout.write(full_md)

        strict = args.strict or os.environ.get("SURFACE_AUDIT_STRICT", "").strip().lower() in {"1", "true", "yes"}
        if strict and report.pr_body_check.checked and not report.pr_body_check.passed:
            return EXIT_POLICY_FAILURE
        return EXIT_OK
    except AuditToolError as exc:
        sys.stderr.write(f"surface-audit error: {exc}\n")
        return EXIT_TOOL_ERROR
    except Exception as exc:  # pragma: no cover
        sys.stderr.write(f"surface-audit unexpected error: {exc}\n")
        return EXIT_TOOL_ERROR
