#!/usr/bin/env python3
"""Public surface auditor for the Pallas workspace.

Compares a branch/commit against the merge-base with a target base branch and
reports public surface impact across four Pallas-specific buckets:

  1.  Stable default-feature Rust API (published crates excluding experimental)
  2a. Feature-gated / unstable Rust API (--all-features delta over default)
  2b. Experimental crate Rust API (pallas-network2, default + feature-gated)
  3.  Wire / CBOR / protocol contracts (codecs, CDDL, mini-protocols, addresses)
  4.  Cargo / packaging contracts (features, non-dev deps, patches, MSRV)

Exit codes:
  0 - Success (or advisory PR-body warning when not in strict mode)
  1 - Strict policy failure (e.g. missing PR justification with --strict)
  2 - Tool or execution error (git/cargo/rustdoc failure, bad arguments)
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass, field
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from typing import Any

EXIT_OK = 0
EXIT_POLICY_FAILURE = 1
EXIT_TOOL_ERROR = 2

GITHUB_COMMENT_LIMIT = 65_536
SAFE_COMMENT_LIMIT = 60_000
COMMENT_MARKER = "<!-- pallas-surface-audit -->"

DEFAULT_EXPERIMENTAL_CRATES = frozenset({"pallas-network2"})
UMBRELLA_CRATE = "pallas"

# Re-export module prefixes inside the umbrella `pallas` crate, longest first.
UMBRELLA_REEXPORT_MAP: tuple[tuple[str, str], ...] = (
    ("pallas::interop::hardano::configs::", "pallas_configs::"),
    ("pallas::interop::hardano::", "pallas_hardano::"),
    ("pallas::interop::utxorpc::", "pallas_utxorpc::"),
    ("pallas::ledger::primitives::", "pallas_primitives::"),
    ("pallas::ledger::traverse::", "pallas_traverse::"),
    ("pallas::ledger::addresses::", "pallas_addresses::"),
    ("pallas::ledger::validate::", "pallas_validate::"),
    ("pallas::txbuilder::", "pallas_txbuilder::"),
    ("pallas::network2::", "pallas_network2::"),
    ("pallas::network::", "pallas_network::"),
    ("pallas::crypto::", "pallas_crypto::"),
    ("pallas::codec::", "pallas_codec::"),
)

AUTO_TRAIT_RE = re.compile(
    r"^impl(?:<[^>]+>)?\s+(?:unsafe\s+)?!?core::(?:"
    r"marker::(?:Send|Sync|Unpin|UnsafeUnpin|Freeze|StructuralPartialEq)|"
    r"panic::(?:unwind_safe::)?(?:UnwindSafe|RefUnwindSafe)"
    r")\s+for\s+"
)

# Wire/CBOR/protocol contract file matchers: (regex, category)
WIRE_PATH_RULES: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"^pallas-primitives/src/dijkstra/.*\.cddl$"), "cddl-schema (unstable/dijkstra)"),
    (re.compile(r"^pallas-primitives/src/.*\.cddl$"), "cddl-schema"),
    (re.compile(r"^pallas-primitives/src/dijkstra/(?:model|native_script)\.rs$"), "primitives-wire (unstable/dijkstra)"),
    (re.compile(r"^pallas-primitives/src/(?:byron|alonzo|babbage|conway)/(?:model|native_script|script_data)\.rs$"), "primitives-wire"),
    (re.compile(r"^pallas-primitives/src/(?:flat_enum|framework|lib|metadatum|native_script|plutus_data)\.rs$"), "primitives-wire"),
    (re.compile(r"^pallas-codec/src/.*\.rs$"), "cbor-flat-codec"),
    (re.compile(r"^pallas-network/src/miniprotocols/.*(?:/|^)(?:codec|protocol|n2n|n2c|primitives|block_query|plutus_data|native_script)\.rs$"), "miniprotocol-wire (network)"),
    (re.compile(r"^pallas-network/src/multiplexer\.rs$"), "multiplexer-wire (network)"),
    (re.compile(r"^pallas-network2/src/protocol/.*\.rs$"), "miniprotocol-wire (network2/experimental)"),
    (re.compile(r"^pallas-network2/src/bearer\.rs$"), "bearer-wire (network2/experimental)"),
    (re.compile(r"^pallas-addresses/src/.*\.rs$"), "address-codec"),
)

CBOR_SIGNAL_RE = re.compile(
    r"#\[(?:n|b|cbor|tag)\s*\(|\b(?:minicbor|Encode|Decode|CborWrap|TagWrap|Nullable|KeyValuePairs|NonEmptyKeyValuePairs|IndefList|DefList|MaybeIndefArray|Set|NonEmptySet)\b"
)

TEST_ONLY_PATH_RE = re.compile(
    r"(?:^|/)(?:tests|benches|examples|test_data)/|(?:^|/)tests\.rs$|\.md$"
)


class AuditToolError(RuntimeError):
    """Raised when an underlying tool (git, cargo, rustdoc, etc.) fails."""


@dataclass(frozen=True)
class CrateInfo:
    name: str
    rel_dir: str
    publish: bool
    is_lib: bool
    features: dict[str, list[str]]
    workspace_deps: tuple[str, ...]

    @property
    def non_default_features(self) -> tuple[str, ...]:
        return tuple(sorted(f for f in self.features if f != "default"))


@dataclass
class ApiDiff:
    removed: list[str] = field(default_factory=list)
    changed: list[tuple[str, str]] = field(default_factory=list)
    added: list[str] = field(default_factory=list)
    omitted_added_auto_traits: int = 0
    umbrella_reexported_removed: int = 0
    umbrella_reexported_changed: int = 0
    umbrella_reexported_added: int = 0

    @property
    def has_breaking(self) -> bool:
        return bool(self.removed or self.changed)

    @property
    def has_additive(self) -> bool:
        return bool(self.added)

    @property
    def is_empty(self) -> bool:
        return not (self.removed or self.changed or self.added)

    def to_dict(self) -> dict[str, Any]:
        return {
            "removed": self.removed,
            "changed": [{"old": old, "new": new} for old, new in self.changed],
            "added": self.added,
            "omitted_added_auto_traits": self.omitted_added_auto_traits,
            "umbrella_reexported": {
                "removed": self.umbrella_reexported_removed,
                "changed": self.umbrella_reexported_changed,
                "added": self.umbrella_reexported_added,
            },
        }


@dataclass
class WireFinding:
    path: str
    category: str
    signals: list[str]
    added_lines: int
    removed_lines: int

    def to_dict(self) -> dict[str, Any]:
        return {
            "path": self.path,
            "category": self.category,
            "signals": self.signals,
            "added_lines": self.added_lines,
            "removed_lines": self.removed_lines,
        }


@dataclass
class CargoFinding:
    manifest: str
    kind: str
    detail: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "manifest": self.manifest,
            "kind": self.kind,
            "detail": self.detail,
        }


@dataclass
class SemverFinding:
    crate: str
    summary: str

    def to_dict(self) -> dict[str, Any]:
        return {"crate": self.crate, "summary": self.summary}


@dataclass
class PrBodyCheck:
    checked: bool
    required: bool
    passed: bool
    status: str  # "not-checked", "not-required", "ok", "missing-section", "missing-explanation"
    message: str
    excerpt: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "checked": self.checked,
            "required": self.required,
            "passed": self.passed,
            "status": self.status,
            "message": self.message,
            "excerpt": self.excerpt,
        }


@dataclass
class AuditReport:
    base_ref: str
    head_ref: str
    merge_base: str
    head_sha: str
    working_tree: bool
    rustdoc_enabled: bool
    toolchain: str | None
    touched_files: list[str]
    audited_crates: list[str]
    stable_default_api: dict[str, ApiDiff]
    stable_feature_api: dict[str, ApiDiff]
    experimental_default_api: dict[str, ApiDiff]
    experimental_feature_api: dict[str, ApiDiff]
    semver_findings: list[SemverFinding]
    wire_findings: list[WireFinding]
    cargo_findings: list[CargoFinding]
    notes: list[str] = field(default_factory=list)
    pr_body_check: PrBodyCheck = field(
        default_factory=lambda: PrBodyCheck(
            checked=False,
            required=False,
            passed=True,
            status="not-checked",
            message="PR body not provided.",
        )
    )

    @property
    def has_stable_breaking(self) -> bool:
        return (
            any(d.has_breaking for d in self.stable_default_api.values())
            or bool(self.semver_findings)
        )

    @property
    def has_stable_additive(self) -> bool:
        return any(d.has_additive for d in self.stable_default_api.values())

    @property
    def has_stable_default(self) -> bool:
        return self.has_stable_breaking or self.has_stable_additive

    @property
    def has_feature_gated(self) -> bool:
        return any(not d.is_empty for d in self.stable_feature_api.values())

    @property
    def has_experimental(self) -> bool:
        return any(not d.is_empty for d in self.experimental_default_api.values()) or any(
            not d.is_empty for d in self.experimental_feature_api.values()
        )

    @property
    def has_wire(self) -> bool:
        return bool(self.wire_findings)

    @property
    def has_cargo(self) -> bool:
        return bool(self.cargo_findings)

    @property
    def has_any_surface_change(self) -> bool:
        return (
            self.has_stable_default
            or self.has_feature_gated
            or self.has_experimental
            or self.has_wire
            or self.has_cargo
        )

    def recommended_labels(self) -> list[str]:
        labels: list[str] = []
        if self.has_stable_breaking:
            labels.append("surface:breaking")
        if self.has_stable_default:
            labels.append("surface:default-api")
        if self.has_feature_gated:
            labels.append("surface:unstable-api")
        if self.has_experimental:
            labels.append("surface:experimental-api")
        if self.has_wire:
            labels.append("surface:wire")
        if self.has_cargo:
            labels.append("surface:cargo")
        if not labels:
            labels.append("surface:internal-only")
        return labels

    def to_dict(self) -> dict[str, Any]:
        return {
            "base_ref": self.base_ref,
            "head_ref": self.head_ref,
            "merge_base": self.merge_base,
            "head_sha": self.head_sha,
            "working_tree": self.working_tree,
            "rustdoc_enabled": self.rustdoc_enabled,
            "toolchain": self.toolchain,
            "touched_files_count": len(self.touched_files),
            "audited_crates": self.audited_crates,
            "summary": {
                "has_any_surface_change": self.has_any_surface_change,
                "stable_default_breaking": self.has_stable_breaking,
                "stable_default_additive": self.has_stable_additive,
                "feature_gated_changed": self.has_feature_gated,
                "experimental_changed": self.has_experimental,
                "wire_changed": self.has_wire,
                "cargo_changed": self.has_cargo,
                "recommended_labels": self.recommended_labels(),
            },
            "buckets": {
                "stable_default_api": {
                    k: v.to_dict() for k, v in sorted(self.stable_default_api.items()) if not v.is_empty
                },
                "stable_feature_api": {
                    k: v.to_dict() for k, v in sorted(self.stable_feature_api.items()) if not v.is_empty
                },
                "experimental_default_api": {
                    k: v.to_dict() for k, v in sorted(self.experimental_default_api.items()) if not v.is_empty
                },
                "experimental_feature_api": {
                    k: v.to_dict() for k, v in sorted(self.experimental_feature_api.items()) if not v.is_empty
                },
                "semver_findings": [f.to_dict() for f in self.semver_findings],
                "wire_findings": [f.to_dict() for f in self.wire_findings],
                "cargo_findings": [f.to_dict() for f in self.cargo_findings],
            },
            "pr_body_check": self.pr_body_check.to_dict(),
            "notes": self.notes,
        }


# ---------------------------------------------------------------------------
# Subprocess & Git Helpers
# ---------------------------------------------------------------------------


def run_cmd(
    args: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    try:
        proc = subprocess.run(
            args,
            cwd=str(cwd),
            env=env,
            text=True,
            capture_output=True,
            check=False,
        )
    except FileNotFoundError as exc:
        raise AuditToolError(f"required command not found: {args[0]}") from exc
    if check and proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise AuditToolError(
            f"command failed (exit {proc.returncode}): {' '.join(args)}\n{detail}"
        )
    return proc


def git_repo_root(start: Path) -> Path:
    proc = run_cmd(["git", "rev-parse", "--show-toplevel"], cwd=start)
    return Path(proc.stdout.strip())


def resolve_default_base(repo_root: Path) -> str:
    for candidate in ("upstream/main", "origin/main", "main"):
        proc = run_cmd(
            ["git", "rev-parse", "--verify", "--quiet", candidate],
            cwd=repo_root,
            check=False,
        )
        if proc.returncode == 0:
            return candidate
    raise AuditToolError(
        "could not resolve default base branch (tried upstream/main, origin/main, main); pass --base"
    )


def git_rev_parse(repo_root: Path, rev: str) -> str:
    return run_cmd(["git", "rev-parse", "--verify", f"{rev}^{{commit}}"], cwd=repo_root).stdout.strip()


def git_merge_base(repo_root: Path, base: str, head: str) -> str:
    return run_cmd(["git", "merge-base", base, head], cwd=repo_root).stdout.strip()


def git_touched_files(
    repo_root: Path,
    merge_base: str,
    head_sha: str,
    *,
    working_tree: bool = False,
) -> list[str]:
    # Always pass --no-renames so path-based matching sees both sides cleanly.
    if working_tree:
        cmd = ["git", "diff", "--name-only", "--no-renames", merge_base]
    else:
        cmd = ["git", "diff", "--name-only", "--no-renames", f"{merge_base}..{head_sha}"]
    proc = run_cmd(cmd, cwd=repo_root)
    files = [line.strip() for line in proc.stdout.splitlines() if line.strip()]
    if working_tree:
        untracked = run_cmd(
            ["git", "ls-files", "--others", "--exclude-standard"],
            cwd=repo_root,
        )
        for line in untracked.stdout.splitlines():
            if line.strip():
                files.append(line.strip())
    return sorted(set(files))


def read_file_at_rev(
    repo_root: Path,
    rev: str | None,
    rel_path: str,
) -> bytes | None:
    if rev is None:
        full = repo_root / rel_path
        if not full.is_file():
            return None
        return full.read_bytes()
    proc = subprocess.run(
        ["git", "show", f"{rev}:{rel_path}"],
        cwd=str(repo_root),
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    return proc.stdout


def path_exists_at_rev(repo_root: Path, rev: str | None, rel_path: str) -> bool:
    if rev is None:
        return (repo_root / rel_path).exists()
    proc = subprocess.run(
        ["git", "cat-file", "-e", f"{rev}:{rel_path}"],
        cwd=str(repo_root),
        capture_output=True,
        check=False,
    )
    return proc.returncode == 0


# ---------------------------------------------------------------------------
# Workspace Discovery & Dependency Graph
# ---------------------------------------------------------------------------


def load_workspace_crates(repo_root: Path, rev: str | None) -> dict[str, CrateInfo]:
    raw_root = read_file_at_rev(repo_root, rev, "Cargo.toml")
    if raw_root is None:
        return {}
    root_toml = tomllib.loads(raw_root.decode("utf-8"))
    members = root_toml.get("workspace", {}).get("members", [])

    # First pass: read member manifests so we know all workspace package names.
    parsed_members: list[tuple[str, dict[str, Any]]] = []
    member_names: set[str] = set()
    for rel_dir in members:
        raw_manifest = read_file_at_rev(repo_root, rev, f"{rel_dir}/Cargo.toml")
        if raw_manifest is None:
            continue
        data = tomllib.loads(raw_manifest.decode("utf-8"))
        name = data.get("package", {}).get("name")
        if name:
            parsed_members.append((rel_dir, data))
            member_names.add(name)

    crates: dict[str, CrateInfo] = {}
    for rel_dir, data in parsed_members:
        pkg = data.get("package", {})
        name = pkg["name"]
        pub_val = pkg.get("publish", True)
        publish = bool(pub_val) if isinstance(pub_val, bool) else len(pub_val) > 0
        is_lib = "lib" in data or path_exists_at_rev(repo_root, rev, f"{rel_dir}/src/lib.rs")
        features_raw = data.get("features", {})
        features = {
            str(k): [str(item) for item in v] if isinstance(v, list) else []
            for k, v in features_raw.items()
        }

        ws_deps: set[str] = set()
        for section in ("dependencies", "build-dependencies"):
            for dep_key, dep_val in data.get(section, {}).items():
                dep_name = dep_val.get("package", dep_key) if isinstance(dep_val, dict) else dep_key
                if dep_name in member_names:
                    ws_deps.add(dep_name)
        for target_cfg in data.get("target", {}).values():
            if not isinstance(target_cfg, dict):
                continue
            for section in ("dependencies", "build-dependencies"):
                for dep_key, dep_val in target_cfg.get(section, {}).items():
                    dep_name = dep_val.get("package", dep_key) if isinstance(dep_val, dict) else dep_key
                    if dep_name in member_names:
                        ws_deps.add(dep_name)

        crates[name] = CrateInfo(
            name=name,
            rel_dir=rel_dir,
            publish=publish,
            is_lib=is_lib,
            features=features,
            workspace_deps=tuple(sorted(ws_deps)),
        )
    return crates


def compute_affected_crates(
    touched_files: list[str],
    base_crates: dict[str, CrateInfo],
    head_crates: dict[str, CrateInfo],
    cargo_findings: list[CargoFinding],
    *,
    direct_only: bool = False,
) -> list[str]:
    """Return sorted published library crate names whose public API could change."""
    all_crates: dict[str, CrateInfo] = {**base_crates, **head_crates}
    published_libs = {
        name for name, info in all_crates.items() if info.publish and info.is_lib
    }

    # Map directory prefix -> crate name (prefer longest dir match).
    dir_to_crate = sorted(
        ((info.rel_dir.rstrip("/") + "/", name) for name, info in all_crates.items()),
        key=lambda item: len(item[0]),
        reverse=True,
    )

    cargo_finding_manifests = {f.manifest for f in cargo_findings}

    directly_touched: set[str] = set()
    for path in touched_files:
        if path == "Cargo.toml":
            # Only trigger broad workspace audit if root Cargo.toml had real contract changes.
            if "Cargo.toml" in cargo_finding_manifests:
                directly_touched.update(published_libs)
            continue
        for prefix, crate_name in dir_to_crate:
            if path.startswith(prefix):
                rel_inside = path[len(prefix) :]
                if TEST_ONLY_PATH_RE.search(rel_inside):
                    break
                if rel_inside == "Cargo.toml" and path not in cargo_finding_manifests:
                    # Dev-dependency or metadata-only manifest edit; no public API impact.
                    break
                if crate_name in published_libs:
                    directly_touched.add(crate_name)
                break

    if direct_only:
        return sorted(directly_touched)

    # Expand to transitive workspace reverse-dependencies (non-dev) across base & head graphs.
    # Exclude the umbrella `pallas` crate from automatic reverse-dep expansion: it only
    # glob-re-exports sub-crates (whose APIs are already audited directly), and auditing
    # `pallas --all-features` would force compiling the entire workspace on small crate PRs.
    # Direct edits to `pallas/src/` or `pallas/Cargo.toml` still audit `pallas` directly.
    reverse_deps: dict[str, set[str]] = {name: set() for name in published_libs}
    for crate_map in (base_crates, head_crates):
        for name, info in crate_map.items():
            if name not in published_libs or name == UMBRELLA_CRATE:
                continue
            for dep in info.workspace_deps:
                if dep in reverse_deps:
                    reverse_deps[dep].add(name)

    affected = set(directly_touched)
    queue = list(directly_touched)
    while queue:
        cur = queue.pop()
        for parent in reverse_deps.get(cur, ()):
            if parent not in affected:
                affected.add(parent)
                queue.append(parent)
    return sorted(affected)


# ---------------------------------------------------------------------------
# Cargo / Packaging Contract Diffing (Bucket 4)
# ---------------------------------------------------------------------------


def _normalize_dep_spec(spec: Any, workspace_version_from: str | None = None, workspace_version_to: str | None = None) -> Any:
    if isinstance(spec, dict):
        return {k: spec[k] for k in sorted(spec)}
    return spec


def _is_pure_release_internal_bump(
    dep_name: str,
    old_spec: Any,
    new_spec: Any,
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> bool:
    if not (old_ws_ver and new_ws_ver and old_ws_ver != new_ws_ver):
        return False
    if not (isinstance(old_spec, dict) and isinstance(new_spec, dict)):
        return False
    if "path" not in old_spec or old_spec.get("path") != new_spec.get("path"):
        return False
    if old_spec.get("version") != f"={old_ws_ver}" or new_spec.get("version") != f"={new_ws_ver}":
        return False
    old_rest = {k: v for k, v in old_spec.items() if k != "version"}
    new_rest = {k: v for k, v in new_spec.items() if k != "version"}
    return old_rest == new_rest


def diff_cargo_manifests(
    repo_root: Path,
    merge_base: str,
    head_rev: str | None,
    touched_files: list[str],
    base_crates: dict[str, CrateInfo],
    head_crates: dict[str, CrateInfo],
) -> list[CargoFinding]:
    """Structurally diff Cargo.toml contracts, ignoring dev-deps and pure release bumps."""
    findings: list[CargoFinding] = []
    published_manifests = {"Cargo.toml"}
    for info in list(base_crates.values()) + list(head_crates.values()):
        if info.publish:
            published_manifests.add(f"{info.rel_dir}/Cargo.toml")

    touched_manifests = sorted(p for p in touched_files if p in published_manifests)
    if not touched_manifests:
        return findings

    raw_root_base = read_file_at_rev(repo_root, merge_base, "Cargo.toml")
    raw_root_head = read_file_at_rev(repo_root, head_rev, "Cargo.toml")
    root_base = tomllib.loads(raw_root_base.decode("utf-8")) if raw_root_base else {}
    root_head = tomllib.loads(raw_root_head.decode("utf-8")) if raw_root_head else {}
    old_ws_ver = root_base.get("workspace", {}).get("package", {}).get("version")
    new_ws_ver = root_head.get("workspace", {}).get("package", {}).get("version")

    for manifest in touched_manifests:
        raw_old = read_file_at_rev(repo_root, merge_base, manifest)
        raw_new = read_file_at_rev(repo_root, head_rev, manifest)
        old_data = tomllib.loads(raw_old.decode("utf-8")) if raw_old else {}
        new_data = tomllib.loads(raw_new.decode("utf-8")) if raw_new else {}

        if manifest == "Cargo.toml":
            findings.extend(_diff_root_manifest(old_data, new_data, old_ws_ver, new_ws_ver))
        else:
            findings.extend(_diff_crate_manifest(manifest, old_data, new_data, old_ws_ver, new_ws_ver))

    return findings


def _diff_dep_table(
    manifest: str,
    section_label: str,
    old_deps: dict[str, Any],
    new_deps: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    out: list[CargoFinding] = []
    all_keys = sorted(set(old_deps) | set(new_deps))
    for key in all_keys:
        if key not in old_deps:
            out.append(CargoFinding(manifest, f"{section_label}-added", f"`{key}` = `{new_deps[key]}`"))
        elif key not in new_deps:
            out.append(CargoFinding(manifest, f"{section_label}-removed", f"`{key}` (was `{old_deps[key]}`)"))
        else:
            old_norm = _normalize_dep_spec(old_deps[key])
            new_norm = _normalize_dep_spec(new_deps[key])
            if old_norm != new_norm:
                if _is_pure_release_internal_bump(key, old_norm, new_norm, old_ws_ver, new_ws_ver):
                    continue
                out.append(
                    CargoFinding(
                        manifest,
                        f"{section_label}-changed",
                        f"`{key}`: `{old_norm}` -> `{new_norm}`",
                    )
                )
    return out


def _diff_root_manifest(
    old_data: dict[str, Any],
    new_data: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    findings: list[CargoFinding] = []
    manifest = "Cargo.toml"

    # Workspace members
    old_members = set(old_data.get("workspace", {}).get("members", []))
    new_members = set(new_data.get("workspace", {}).get("members", []))
    for m in sorted(new_members - old_members):
        findings.append(CargoFinding(manifest, "workspace-member-added", f"`{m}`"))
    for m in sorted(old_members - new_members):
        findings.append(CargoFinding(manifest, "workspace-member-removed", f"`{m}`"))

    # MSRV / edition
    old_pkg = old_data.get("workspace", {}).get("package", {})
    new_pkg = new_data.get("workspace", {}).get("package", {})
    for field_name in ("rust-version", "edition", "license"):
        if old_pkg.get(field_name) != new_pkg.get(field_name):
            findings.append(
                CargoFinding(
                    manifest,
                    f"workspace-{field_name}",
                    f"`{old_pkg.get(field_name)}` -> `{new_pkg.get(field_name)}`",
                )
            )

    # [workspace.dependencies]
    findings.extend(
        _diff_dep_table(
            manifest,
            "workspace-dependency",
            old_data.get("workspace", {}).get("dependencies", {}),
            new_data.get("workspace", {}).get("dependencies", {}),
            old_ws_ver,
            new_ws_ver,
        )
    )

    # [patch.*]
    old_patch = old_data.get("patch", {})
    new_patch = new_data.get("patch", {})
    for registry in sorted(set(old_patch) | set(new_patch)):
        old_reg = old_patch.get(registry, {})
        new_reg = new_patch.get(registry, {})
        if isinstance(old_reg, dict) and isinstance(new_reg, dict):
            findings.extend(
                _diff_dep_table(
                    manifest,
                    f"patch.{registry}",
                    old_reg,
                    new_reg,
                    old_ws_ver,
                    new_ws_ver,
                )
            )

    return findings


def _diff_crate_manifest(
    manifest: str,
    old_data: dict[str, Any],
    new_data: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    findings: list[CargoFinding] = []
    if not old_data and new_data:
        findings.append(CargoFinding(manifest, "crate-added", f"`{new_data.get('package', {}).get('name', manifest)}`"))
        return findings
    if old_data and not new_data:
        findings.append(CargoFinding(manifest, "crate-removed", f"`{old_data.get('package', {}).get('name', manifest)}`"))
        return findings

    # [package] contract fields
    old_pkg = old_data.get("package", {})
    new_pkg = new_data.get("package", {})
    for field_name in ("publish", "rust-version", "edition"):
        if old_pkg.get(field_name) != new_pkg.get(field_name):
            findings.append(
                CargoFinding(
                    manifest,
                    f"package-{field_name}",
                    f"`{old_pkg.get(field_name)}` -> `{new_pkg.get(field_name)}`",
                )
            )

    # [features]
    old_feats = old_data.get("features", {})
    new_feats = new_data.get("features", {})
    for feat in sorted(set(old_feats) | set(new_feats)):
        if feat not in old_feats:
            findings.append(CargoFinding(manifest, "feature-added", f"`{feat}` = `{new_feats[feat]}`"))
        elif feat not in new_feats:
            findings.append(CargoFinding(manifest, "feature-removed", f"`{feat}` (was `{old_feats[feat]}`)"))
        elif old_feats[feat] != new_feats[feat]:
            findings.append(
                CargoFinding(
                    manifest,
                    "feature-changed",
                    f"`{feat}`: `{old_feats[feat]}` -> `{new_feats[feat]}`",
                )
            )

    # Non-dev dependencies
    for section in ("dependencies", "build-dependencies"):
        findings.extend(
            _diff_dep_table(
                manifest,
                section,
                old_data.get(section, {}),
                new_data.get(section, {}),
                old_ws_ver,
                new_ws_ver,
            )
        )

    # Target-specific non-dev dependencies
    old_targets = old_data.get("target", {})
    new_targets = new_data.get("target", {})
    for target in sorted(set(old_targets) | set(new_targets)):
        ot = old_targets.get(target, {}) if isinstance(old_targets.get(target), dict) else {}
        nt = new_targets.get(target, {}) if isinstance(new_targets.get(target), dict) else {}
        for section in ("dependencies", "build-dependencies"):
            findings.extend(
                _diff_dep_table(
                    manifest,
                    f"target.{target}.{section}",
                    ot.get(section, {}),
                    nt.get(section, {}),
                    old_ws_ver,
                    new_ws_ver,
                )
            )

    return findings


# ---------------------------------------------------------------------------
# Wire / CBOR / Protocol Contract Detection (Bucket 3)
# ---------------------------------------------------------------------------


def match_wire_category(path: str) -> str | None:
    if TEST_ONLY_PATH_RE.search(path):
        return None
    for pattern, category in WIRE_PATH_RULES:
        if pattern.match(path):
            return category
    return None


def _is_comment_or_blank(line: str) -> bool:
    stripped = line.strip()
    return not stripped or stripped.startswith("//")


HUNK_HEADER_RE = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
CFG_TEST_RE = re.compile(r"^\s*#\[\s*cfg\s*\(\s*(?:test|all\([^)]*\btest\b[^)]*\))\s*\)\s*\]")


def _cfg_test_line_ranges(source: str) -> list[tuple[int, int]]:
    """Return inclusive 1-based line ranges covered by top-level #[cfg(test)] items."""
    lines = source.splitlines()
    ranges: list[tuple[int, int]] = []
    i = 0
    n = len(lines)
    while i < n:
        if CFG_TEST_RE.match(lines[i]):
            start_line = i + 1
            brace_depth = 0
            saw_brace = False
            j = i
            while j < n:
                # Ignore string/comment braces coarsely by stripping // comments.
                code = lines[j].split("//", 1)[0]
                for ch in code:
                    if ch == "{":
                        brace_depth += 1
                        saw_brace = True
                    elif ch == "}":
                        brace_depth -= 1
                if saw_brace and brace_depth <= 0:
                    ranges.append((start_line, j + 1))
                    i = j + 1
                    break
                if not saw_brace and code.rstrip().endswith(";") and j > i:
                    ranges.append((start_line, j + 1))
                    i = j + 1
                    break
                j += 1
            else:
                ranges.append((start_line, n))
                break
        else:
            i += 1
    return ranges


def _line_in_ranges(lineno: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= lineno <= end for start, end in ranges)


def detect_wire_findings(
    repo_root: Path,
    merge_base: str,
    head_sha: str,
    touched_files: list[str],
    *,
    working_tree: bool = False,
) -> list[WireFinding]:
    candidates: list[tuple[str, str]] = []
    for path in touched_files:
        cat = match_wire_category(path)
        if cat is not None:
            candidates.append((path, cat))

    head_rev = None if working_tree else head_sha
    findings: list[WireFinding] = []
    for path, category in candidates:
        if working_tree:
            cmd = ["git", "diff", "--no-renames", "-U0", merge_base, "--", path]
        else:
            cmd = ["git", "diff", "--no-renames", "-U0", f"{merge_base}..{head_sha}", "--", path]
        proc = run_cmd(cmd, cwd=repo_root)
        diff_text = proc.stdout

        # Handle brand-new untracked file in working_tree mode.
        if not diff_text and working_tree and (repo_root / path).is_file():
            content = (repo_root / path).read_text(encoding="utf-8", errors="replace")
            test_ranges = _cfg_test_line_ranges(content) if path.endswith(".rs") else []
            code_lines = [
                ln
                for idx, ln in enumerate(content.splitlines(), start=1)
                if not _is_comment_or_blank(ln) and not _line_in_ranges(idx, test_ranges)
            ]
            if not code_lines:
                continue
            signals = _extract_wire_signals(path, category, code_lines)
            findings.append(
                WireFinding(
                    path=path,
                    category=category,
                    signals=signals,
                    added_lines=len(code_lines),
                    removed_lines=0,
                )
            )
            continue

        base_test_ranges: list[tuple[int, int]] = []
        head_test_ranges: list[tuple[int, int]] = []
        if path.endswith(".rs"):
            raw_base = read_file_at_rev(repo_root, merge_base, path)
            raw_head = read_file_at_rev(repo_root, head_rev, path)
            if raw_base:
                base_test_ranges = _cfg_test_line_ranges(raw_base.decode("utf-8", errors="replace"))
            if raw_head:
                head_test_ranges = _cfg_test_line_ranges(raw_head.decode("utf-8", errors="replace"))

        added_code: list[str] = []
        removed_code: list[str] = []
        old_line = 0
        new_line = 0
        for raw_line in diff_text.splitlines():
            m_hunk = HUNK_HEADER_RE.match(raw_line)
            if m_hunk:
                old_line = int(m_hunk.group(1))
                new_line = int(m_hunk.group(3))
                continue
            if raw_line.startswith("+++") or raw_line.startswith("---"):
                continue
            if raw_line.startswith("+"):
                body = raw_line[1:]
                if not _is_comment_or_blank(body) and not _line_in_ranges(new_line, head_test_ranges):
                    added_code.append(body)
                new_line += 1
            elif raw_line.startswith("-"):
                body = raw_line[1:]
                if not _is_comment_or_blank(body) and not _line_in_ranges(old_line, base_test_ranges):
                    removed_code.append(body)
                old_line += 1

        if not added_code and not removed_code:
            continue

        signals = _extract_wire_signals(path, category, added_code + removed_code)
        findings.append(
            WireFinding(
                path=path,
                category=category,
                signals=signals,
                added_lines=len(added_code),
                removed_lines=len(removed_code),
            )
        )
    return findings


def _extract_wire_signals(path: str, category: str, changed_code_lines: list[str]) -> list[str]:
    signals: list[str] = []
    joined = "\n".join(changed_code_lines)
    if path.endswith(".cddl"):
        signals.append("cddl-definition")
    if CBOR_SIGNAL_RE.search(joined):
        signals.append("cbor-codec-or-tags")
    if "miniprotocol-wire" in category or "multiplexer" in category or "bearer" in category:
        signals.append("protocol-wire-codec")
    if "address-codec" in category:
        signals.append("address-encoding")
    if not signals:
        signals.append("wire-model-change")
    return signals


# ---------------------------------------------------------------------------
# Public Rust API Diffing via cargo-public-api (Buckets 1, 2a, 2b)
# ---------------------------------------------------------------------------


def api_item_key(line: str) -> str:
    """Extract a canonical identity key for a cargo-public-api line so changes pair cleanly."""
    s = line.strip()
    if s.startswith("impl"):
        return s

    # Functions / methods (including generic receivers and `<Type as Trait>::method`):
    # `pub [const] [async] [unsafe] [extern "..."] fn <path>(...) -> ...`
    m = re.match(
        r"^(pub\s+(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\"[^\"]+\"\s+)?fn\s+)(.+?)\(",
        s,
    )
    if m:
        fn_prefix, fn_path = m.group(1), m.group(2).strip()
        # Strip trailing method-level generic parameters `<...>` while keeping `<Type as Trait>::method`.
        if "::" in fn_path:
            head_part, last_seg = fn_path.rsplit("::", 1)
            last_seg = re.sub(r"<.*>$", "", last_seg)
            fn_path = f"{head_part}::{last_seg}"
        else:
            fn_path = re.sub(r"<.*>$", "", fn_path)
        return f"fn:{fn_prefix}{fn_path}"

    # Struct field: `pub crate::Foo::field: Type` (including generic struct `Foo<T>::field: Type`)
    m = re.match(r"^(pub\s+[^\s(]+::[A-Za-z_][A-Za-z0-9_]*)\s*:", s)
    if m:
        return f"field:{m.group(1)}"

    # Types / structs / enums / traits / mods / consts / statics / macros
    m = re.match(
        r"^(pub\s+(?:mod|struct|enum|union|trait|unsafe\s+trait|type|const|static|macro)\s+[A-Za-z0-9_:]+)",
        s,
    )
    if m:
        return f"item:{m.group(1)}"

    # Enum variants (unit, tuple, or struct variant header)
    m = re.match(r"^(pub\s+[A-Za-z0-9_:]+)(?:\(|$|\s*=)", s)
    if m:
        return f"variant:{m.group(1)}"

    return s


def diff_public_api_lines(base_lines: list[str], head_lines: list[str]) -> ApiDiff:
    """Compute removed / changed / added diff between two cargo-public-api dumps."""
    base_set = set(base_lines)
    head_set = set(head_lines)

    raw_removed = sorted(base_set - head_set)
    raw_added = sorted(head_set - base_set)

    # Group by canonical item key to pair modifications as `changed`.
    rem_by_key: dict[str, list[str]] = {}
    for line in raw_removed:
        rem_by_key.setdefault(api_item_key(line), []).append(line)

    add_by_key: dict[str, list[str]] = {}
    for line in raw_added:
        add_by_key.setdefault(api_item_key(line), []).append(line)

    diff = ApiDiff()
    for key in sorted(set(rem_by_key) | set(add_by_key)):
        rems = rem_by_key.get(key, [])
        adds = add_by_key.get(key, [])
        if len(rems) == 1 and len(adds) == 1:
            diff.changed.append((rems[0], adds[0]))
        else:
            diff.removed.extend(rems)
            for line in adds:
                if AUTO_TRAIT_RE.match(line):
                    diff.omitted_added_auto_traits += 1
                else:
                    diff.added.append(line)

    def _item_sort_key(line: str) -> tuple[int, str]:
        # Surface primary declarations (pub mod/struct/enum/trait/fn/type/const) ahead of `impl` blocks.
        if line.startswith("impl"):
            return (1, line)
        return (0, line)

    diff.removed.sort(key=_item_sort_key)
    diff.changed.sort(key=lambda pair: _item_sort_key(pair[0]))
    diff.added.sort(key=_item_sort_key)
    return diff


def normalize_umbrella_line(line: str) -> str:
    """Rewrite a `pallas::...` API line to its underlying sub-crate path when applicable."""
    out = line
    for umbrella_prefix, subcrate_prefix in UMBRELLA_REEXPORT_MAP:
        if umbrella_prefix in out:
            out = out.replace(umbrella_prefix, subcrate_prefix)
    return out


def deduplicate_umbrella_diff(
    umbrella_diff: ApiDiff,
    subcrate_diffs: dict[str, ApiDiff],
) -> ApiDiff:
    """Filter out umbrella `pallas` re-export items already reported by a sub-crate."""
    sub_removed: set[str] = set()
    sub_changed: set[tuple[str, str]] = set()
    sub_added: set[str] = set()
    for crate, d in subcrate_diffs.items():
        if crate == UMBRELLA_CRATE:
            continue
        sub_removed.update(d.removed)
        sub_changed.update(d.changed)
        sub_added.update(d.added)

    filtered = ApiDiff(omitted_added_auto_traits=umbrella_diff.omitted_added_auto_traits)
    for line in umbrella_diff.removed:
        norm = normalize_umbrella_line(line)
        if norm != line and norm in sub_removed:
            filtered.umbrella_reexported_removed += 1
        else:
            filtered.removed.append(line)
    for old, new in umbrella_diff.changed:
        norm_old = normalize_umbrella_line(old)
        norm_new = normalize_umbrella_line(new)
        if (norm_old != old or norm_new != new) and (norm_old, norm_new) in sub_changed:
            filtered.umbrella_reexported_changed += 1
        else:
            filtered.changed.append((old, new))
    for line in umbrella_diff.added:
        norm = normalize_umbrella_line(line)
        if norm != line and norm in sub_added:
            filtered.umbrella_reexported_added += 1
        else:
            filtered.added.append(line)
    return filtered


def detect_nightly_toolchain(repo_root: Path, requested: str | None) -> str:
    if requested:
        return requested
    env_tc = os.environ.get("SURFACE_AUDIT_TOOLCHAIN")
    if env_tc:
        return env_tc

    proc = run_cmd(["rustup", "toolchain", "list"], cwd=repo_root, check=False)
    installed = [
        line.split()[0]
        for line in proc.stdout.splitlines()
        if line.strip()
    ]

    # Prefer the CI-pinned nightly if present.
    for tc in installed:
        if tc.startswith("nightly-2026-05-25"):
            return "nightly-2026-05-25"

    # Next prefer rust-toolchain.toml if it specifies a nightly channel.
    rt_file = repo_root / "rust-toolchain.toml"
    if rt_file.is_file():
        rt = tomllib.loads(rt_file.read_text(encoding="utf-8"))
        channel = rt.get("toolchain", {}).get("channel", "")
        if channel.startswith("nightly"):
            for tc in installed:
                if tc.startswith(channel):
                    return channel

    # Fallback to any installed nightly toolchain.
    for tc in installed:
        if tc.startswith("nightly"):
            return tc.split("-x86_64")[0].split("-aarch64")[0]

    raise AuditToolError(
        "no nightly Rust toolchain installed for cargo-public-api; install e.g. `rustup toolchain install nightly-2026-05-25` or pass --toolchain"
    )


def dump_crate_public_api(
    workspace_dir: Path,
    crate: str,
    toolchain: str,
    *,
    all_features: bool,
    target_dir: Path,
) -> list[str]:
    if shutil.which("cargo-public-api") is None:
        raise AuditToolError(
            "cargo-public-api not found on PATH; install with `cargo install --locked cargo-public-api@0.52.0`"
        )
    cmd = [
        "cargo",
        f"+{toolchain}",
        "public-api",
        "-p",
        crate,
        "-s",
        "--color=never",
    ]
    if all_features:
        cmd.append("--all-features")
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(target_dir)
    proc = run_cmd(cmd, cwd=workspace_dir, env=env)
    return [line for line in proc.stdout.splitlines() if line.strip()]


def run_semver_checks(
    repo_root: Path,
    merge_base: str,
    crates: list[str],
    mode: str,
) -> tuple[list[SemverFinding], str | None]:
    if mode == "never" or not crates:
        return [], None
    if shutil.which("cargo-semver-checks") is None:
        if mode == "always":
            raise AuditToolError("cargo-semver-checks requested (--semver-checks=always) but not found on PATH")
        return [], "cargo-semver-checks not installed; skipped semantic breaking lints (install `cargo-semver-checks` or run in CI)."

    cmd = [
        "cargo",
        "semver-checks",
        "check-release",
        "--baseline-rev",
        merge_base,
        "--release-type",
        "minor",
    ]
    for crate in crates:
        cmd.extend(["-p", crate])
    proc = run_cmd(cmd, cwd=repo_root, check=False)
    if proc.returncode == 0:
        return [], None
    output = (proc.stdout + "\n" + proc.stderr).strip()
    findings: list[SemverFinding] = []
    current_crate = "workspace"
    for line in output.splitlines():
        m_crate = re.search(r"Checking\s+([A-Za-z0-9_-]+)\s+v", line)
        if m_crate:
            current_crate = m_crate.group(1)
        if "--- failure " in line or line.strip().startswith("FAIL "):
            findings.append(SemverFinding(crate=current_crate, summary=line.strip()))
    if not findings:
        # Non-zero exit without recognizable lint lines -> treat as tool failure.
        raise AuditToolError(f"cargo-semver-checks failed unexpectedly:\n{output[-1200:]}")
    return findings, None


# ---------------------------------------------------------------------------
# PR Body Validation
# ---------------------------------------------------------------------------

PR_SECTION_HEADER_RE = re.compile(r"^#{2,3}\s+Public\s+Surface\s+Impact\s*$", re.IGNORECASE | re.MULTILINE)
NEXT_SECTION_RE = re.compile(r"^#{1,3}\s+\S", re.MULTILINE)
HTML_COMMENT_RE = re.compile(r"<!--.*?-->", re.DOTALL)
CHECKBOX_LINE_RE = re.compile(r"^\s*[-*]\s*\[[ xX]\]\s*.*$")
NO_SURFACE_CHECKBOX_RE = re.compile(
    r"^\s*[-*]\s*\[[xX]\]\s*No\s+public\s+surface\s+changes\b",
    re.IGNORECASE | re.MULTILINE,
)
PLACEHOLDER_ONLY_RE = re.compile(
    r"^(?:none|n/?a|no\s+public\s+surface\s+(?:impact|changes?)|tbd|todo|placeholder|describe\s+.*)\.?$",
    re.IGNORECASE,
)


def extract_surface_impact_section(pr_body: str) -> str | None:
    match = PR_SECTION_HEADER_RE.search(pr_body)
    if not match:
        return None
    rest = pr_body[match.end() :]
    next_heading = NEXT_SECTION_RE.search(rest)
    if next_heading:
        return rest[: next_heading.start()]
    return rest


def clean_pr_section_prose(section: str) -> str:
    without_comments = HTML_COMMENT_RE.sub("", section)
    prose_lines: list[str] = []
    for raw in without_comments.splitlines():
        line = raw.strip()
        if not line:
            continue
        if CHECKBOX_LINE_RE.match(line):
            continue
        if line.startswith(">"):
            # Strip template blockquote prompts if untouched; keep user text? No, ignore pure template prompts starting with `>`.
            continue
        # Strip leading markdown list bullet or bold prompt labels
        cleaned = re.sub(r"^[-*]\s+", "", line).strip()
        if cleaned:
            prose_lines.append(cleaned)
    return "\n".join(prose_lines).strip()


def validate_pr_body(pr_body: str, *, surface_changed: bool) -> PrBodyCheck:
    if not surface_changed:
        return PrBodyCheck(
            checked=True,
            required=False,
            passed=True,
            status="not-required",
            message="No public surface changes detected; PR justification not required.",
        )

    section = extract_surface_impact_section(pr_body)
    if section is None:
        return PrBodyCheck(
            checked=True,
            required=True,
            passed=False,
            status="missing-section",
            message=(
                "Public surface changed, but PR description is missing a "
                "`## Public Surface Impact` section explaining what changed and why it is minimal and necessary."
            ),
        )

    section_no_comments = HTML_COMMENT_RE.sub("", section)
    if NO_SURFACE_CHECKBOX_RE.search(section_no_comments):
        return PrBodyCheck(
            checked=True,
            required=True,
            passed=False,
            status="contradictory-checkbox",
            message=(
                "Public surface changed, but `No public surface changes` is checked in "
                "`## Public Surface Impact`; uncheck it and describe what changed and why it is minimal and necessary."
            ),
        )

    prose = clean_pr_section_prose(section)
    compact = re.sub(r"\s+", " ", prose).strip()
    if len(compact) < 15 or PLACEHOLDER_ONLY_RE.match(compact):
        return PrBodyCheck(
            checked=True,
            required=True,
            passed=False,
            status="missing-explanation",
            message=(
                "`## Public Surface Impact` section was found, but does not include a short explanation "
                "of what changed and why it is minimal and necessary."
            ),
            excerpt=compact,
        )

    return PrBodyCheck(
        checked=True,
        required=True,
        passed=True,
        status="ok",
        message="`## Public Surface Impact` justification provided.",
        excerpt=compact[:240],
    )


# ---------------------------------------------------------------------------
# Markdown Rendering & Safe GitHub Comment Truncation
# ---------------------------------------------------------------------------


def _render_api_bucket_md(
    title: str,
    diffs: dict[str, ApiDiff],
    *,
    semver_findings: list[SemverFinding] | None = None,
    max_items_per_group: int = 40,
) -> list[str]:
    non_empty = {k: v for k, v in sorted(diffs.items()) if not v.is_empty}
    semver_findings = semver_findings or []
    if not non_empty and not semver_findings:
        return []

    lines = [f"### {title}", ""]
    if semver_findings:
        lines.append("**Semantic breaking checks (`cargo-semver-checks`):**")
        for f in semver_findings[:max_items_per_group]:
            lines.append(f"- `{f.crate}`: {f.summary}")
        if len(semver_findings) > max_items_per_group:
            lines.append(f"- *…and {len(semver_findings) - max_items_per_group} more*")
        lines.append("")

    for crate, d in non_empty.items():
        counts = []
        if d.removed:
            counts.append(f"-{len(d.removed)} removed")
        if d.changed:
            counts.append(f"~{len(d.changed)} changed")
        if d.added:
            counts.append(f"+{len(d.added)} added")
        reexp_total = (
            d.umbrella_reexported_removed
            + d.umbrella_reexported_changed
            + d.umbrella_reexported_added
        )
        suffix = f" *(+{reexp_total} re-exports deduplicated from sub-crates)*" if reexp_total else ""
        lines.append(f"<details><summary><code>{crate}</code> ({', '.join(counts)}){suffix}</summary>")
        lines.append("")
        if d.removed:
            lines.append("**Removed (breaking):**")
            lines.append("```rust")
            for item in d.removed[:max_items_per_group]:
                lines.append(f"- {item}")
            if len(d.removed) > max_items_per_group:
                lines.append(f"// ... and {len(d.removed) - max_items_per_group} more removed items")
            lines.append("```")
        if d.changed:
            lines.append("**Changed (breaking):**")
            lines.append("```rust")
            for old, new in d.changed[:max_items_per_group]:
                lines.append(f"- {old}")
                lines.append(f"+ {new}")
            if len(d.changed) > max_items_per_group:
                lines.append(f"// ... and {len(d.changed) - max_items_per_group} more changed items")
            lines.append("```")
        if d.added:
            lines.append("**Added (additive):**")
            lines.append("```rust")
            for item in d.added[:max_items_per_group]:
                lines.append(f"+ {item}")
            if len(d.added) > max_items_per_group:
                lines.append(f"// ... and {len(d.added) - max_items_per_group} more added items")
            lines.append("```")
        if d.omitted_added_auto_traits:
            lines.append(
                f"*Omitted {d.omitted_added_auto_traits} added auto-trait impl(s) (`Send`/`Sync`/`Unpin`/etc.).*"
            )
        lines.append("</details>")
        lines.append("")
    return lines


def render_markdown(report: AuditReport, *, max_chars: int | None = None) -> str:
    lines: list[str] = [
        COMMENT_MARKER,
        "## Public Surface Audit",
        "",
    ]

    if not report.has_any_surface_change:
        lines.append("**No public surface changes detected** (internal / tests / docs / examples only).")
    elif report.has_stable_breaking:
        lines.append("**Breaking change detected** on stable default-feature public surface.")
    elif report.has_stable_default:
        lines.append("**Additive stable default-feature Rust API changes detected.**")
    else:
        lines.append("**No stable default-feature Rust API changes**; surface impact is scoped to feature-gated, experimental, wire, or Cargo contracts.")

    lines.extend([
        "",
        f"- **Range:** `merge-base({report.base_ref}, {report.head_ref})` = `{report.merge_base[:10]}` -> `{report.head_sha[:10]}`"
        + (" *(+ working tree)*" if report.working_tree else ""),
        f"- **Audited crates:** {', '.join(f'`{c}`' for c in report.audited_crates) if report.audited_crates else '_none_'}",
        f"- **Suggested labels:** {', '.join(f'`{lbl}`' for lbl in report.recommended_labels())}",
        "",
        "| Bucket | Status | Details |",
        "| --- | --- | --- |",
    ])

    def _bucket_count(diffs: dict[str, ApiDiff]) -> tuple[int, int, int]:
        rem = sum(len(d.removed) for d in diffs.values())
        chg = sum(len(d.changed) for d in diffs.values())
        add = sum(len(d.added) for d in diffs.values())
        return rem, chg, add

    rem, chg, add = _bucket_count(report.stable_default_api)
    sem = len(report.semver_findings)
    if not report.rustdoc_enabled:
        b1_status, b1_detail = "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"
    elif rem or chg or sem:
        b1_status = "Breaking"
        b1_detail = f"-{rem} removed, ~{chg} changed, +{add} added" + (f", {sem} semver lint(s)" if sem else "")
    elif add:
        b1_status = "Additive"
        b1_detail = f"+{add} added across {sum(1 for d in report.stable_default_api.values() if not d.is_empty)} crate(s)"
    else:
        b1_status, b1_detail = "None", "No default-feature API changes"
    lines.append(f"| 1. Stable Default-Feature Rust API | **{b1_status}** | {b1_detail} |")

    f_rem, f_chg, f_add = _bucket_count(report.stable_feature_api)
    if not report.rustdoc_enabled:
        b2a_status, b2a_detail = "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"
    elif f_rem or f_chg or f_add:
        b2a_status = "Changed"
        b2a_detail = f"-{f_rem} removed, ~{f_chg} changed, +{f_add} added (`--all-features` delta)"
    else:
        b2a_status, b2a_detail = "None", "No feature-gated / `unstable` delta"
    lines.append(f"| 2a. Feature-Gated / `unstable` Rust API | **{b2a_status}** | {b2a_detail} |")

    e_def = _bucket_count(report.experimental_default_api)
    e_feat = _bucket_count(report.experimental_feature_api)
    e_total = sum(e_def) + sum(e_feat)
    if not report.rustdoc_enabled:
        b2b_status, b2b_detail = "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"
    elif e_total:
        b2b_status = "Changed"
        b2b_detail = (
            f"default: -{e_def[0]}/~{e_def[1]}/+{e_def[2]}; "
            f"feature-gated: -{e_feat[0]}/~{e_feat[1]}/+{e_feat[2]}"
        )
    else:
        b2b_status, b2b_detail = "None", "No `pallas-network2` API changes"
    lines.append(f"| 2b. Experimental (`pallas-network2`) API | **{b2b_status}** | {b2b_detail} |")

    if report.wire_findings:
        b3_status = "Changed"
        b3_detail = f"{len(report.wire_findings)} wire/codec file(s) modified"
    else:
        b3_status, b3_detail = "None", "No wire/CBOR/protocol codec files touched"
    lines.append(f"| 3. Wire / CBOR / Protocol Contracts | **{b3_status}** | {b3_detail} |")

    if report.cargo_findings:
        b4_status = "Changed"
        b4_detail = f"{len(report.cargo_findings)} Cargo contract change(s)"
    else:
        b4_status, b4_detail = "None", "No feature/dependency/MSRV/patch changes"
    lines.append(f"| 4. Cargo / Packaging Contracts | **{b4_status}** | {b4_detail} |")

    lines.append("")

    # PR justification status
    if report.pr_body_check.checked:
        icon = "PASS" if report.pr_body_check.passed else "ADVISORY"
        lines.append(f"**PR Justification (`## Public Surface Impact`):** **{icon}** — {report.pr_body_check.message}")
        lines.append("")

    # Detailed sections
    lines.extend(
        _render_api_bucket_md(
            "1. Stable Default-Feature Rust API",
            report.stable_default_api,
            semver_findings=report.semver_findings,
        )
    )
    lines.extend(
        _render_api_bucket_md(
            "2a. Feature-Gated / `unstable` Rust API (`--all-features` delta)",
            report.stable_feature_api,
        )
    )
    if report.has_experimental:
        lines.extend(
            _render_api_bucket_md(
                "2b. Experimental (`pallas-network2`) — Default Features",
                report.experimental_default_api,
            )
        )
        lines.extend(
            _render_api_bucket_md(
                "2b. Experimental (`pallas-network2`) — Feature-Gated Delta",
                report.experimental_feature_api,
            )
        )

    if report.wire_findings:
        lines.append("### 3. Wire / CBOR / Protocol Contracts")
        lines.append("")
        for wf in report.wire_findings:
            sigs = ", ".join(f"`{s}`" for s in wf.signals)
            lines.append(
                f"- `{wf.path}` ({wf.category}; +{wf.added_lines}/-{wf.removed_lines} code lines; {sigs})"
            )
        lines.append("")

    if report.cargo_findings:
        lines.append("### 4. Cargo / Packaging Contracts")
        lines.append("")
        for cf in report.cargo_findings:
            lines.append(f"- `{cf.manifest}` (`{cf.kind}`): {cf.detail}")
        lines.append("")

    if report.notes:
        lines.append("### Notes")
        lines.append("")
        for note in report.notes:
            lines.append(f"- {note}")
        lines.append("")

    lines.append(
        f"_Run locally to inspect or shrink public surface:_ `./scripts/surface-audit --base {report.base_ref}`"
    )
    rendered = "\n".join(lines).rstrip() + "\n"
    if max_chars is not None:
        return truncate_markdown(rendered, max_chars=max_chars, base_ref=report.base_ref)
    return rendered


def truncate_markdown(markdown: str, *, max_chars: int = SAFE_COMMENT_LIMIT, base_ref: str = "upstream/main") -> str:
    if len(markdown) <= max_chars:
        return markdown
    footer = (
        "\n\n---\n"
        f"> Report truncated to stay under GitHub's {GITHUB_COMMENT_LIMIT:,}-character comment limit.\n"
        "> See the workflow job summary (`$GITHUB_STEP_SUMMARY`) for the full report, "
        f"or run `./scripts/surface-audit --base {base_ref}` locally.\n"
    )
    budget = max(0, max_chars - len(footer))
    cut = markdown[:budget]
    # Close any dangling fenced code block or <details> tag safely.
    if "\n" in cut:
        cut = cut.rsplit("\n", 1)[0]
    if cut.count("```") % 2 == 1:
        cut += "\n```"
    open_details = cut.count("<details>") - cut.count("</details>")
    if open_details > 0:
        cut += "\n" + ("</details>\n" * open_details)
    return cut.rstrip() + footer


# ---------------------------------------------------------------------------
# End-to-End Audit Orchestration
# ---------------------------------------------------------------------------


def _init_worktree_submodules(repo_root: Path, wt: Path) -> None:
    """Initialize worktree submodules from local repo clones when present."""
    gitmodules = wt / ".gitmodules"
    if not gitmodules.is_file():
        return
    proc = run_cmd(
        ["git", "config", "--file", str(gitmodules), "--get-regexp", r"^submodule\..*\.path$"],
        cwd=wt,
        check=False,
    )
    if proc.returncode != 0:
        return
    for line in proc.stdout.splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) != 2:
            continue
        sub_path = parts[1]
        local_ref = repo_root / sub_path
        if (local_ref / ".git").exists():
            run_cmd(
                ["git", "submodule", "update", "--init", "--reference", str(local_ref), "--", sub_path],
                cwd=wt,
                check=False,
            )


def run_audit(
    *,
    repo_root: Path,
    base_ref: str,
    head_ref: str,
    working_tree: bool,
    no_rustdoc: bool,
    direct_only: bool,
    toolchain: str | None,
    semver_mode: str,
    experimental_crates: frozenset[str],
    pr_body: str | None,
    target_dir: Path | None,
) -> AuditReport:
    head_sha = git_rev_parse(repo_root, head_ref)
    merge_base = git_merge_base(repo_root, base_ref, head_sha)
    head_manifest_rev = None if working_tree else head_sha

    touched_files = git_touched_files(
        repo_root,
        merge_base,
        head_sha,
        working_tree=working_tree,
    )
    base_crates = load_workspace_crates(repo_root, merge_base)
    head_crates = load_workspace_crates(repo_root, head_manifest_rev)

    cargo_findings = diff_cargo_manifests(
        repo_root,
        merge_base,
        head_manifest_rev,
        touched_files,
        base_crates,
        head_crates,
    )
    wire_findings = detect_wire_findings(
        repo_root,
        merge_base,
        head_sha,
        touched_files,
        working_tree=working_tree,
    )
    audited_crates = compute_affected_crates(
        touched_files,
        base_crates,
        head_crates,
        cargo_findings,
        direct_only=direct_only,
    )

    stable_default_api: dict[str, ApiDiff] = {}
    stable_feature_api: dict[str, ApiDiff] = {}
    experimental_default_api: dict[str, ApiDiff] = {}
    experimental_feature_api: dict[str, ApiDiff] = {}
    semver_findings: list[SemverFinding] = []
    notes: list[str] = []
    resolved_toolchain: str | None = None

    if not no_rustdoc and audited_crates:
        resolved_toolchain = detect_nightly_toolchain(repo_root, toolchain)
        shared_target = target_dir or (repo_root / "target" / "surface-audit")
        # Keep base and head CARGO_TARGET_DIRs separate so workspace crates with
        # identical names/versions (e.g. pallas-codec v1.5.1) never collide in
        # rustdoc/rmeta caches when a PR adds an item in crate A and uses it in B.
        base_target = shared_target / "base"
        head_target = shared_target / "head"
        base_target.mkdir(parents=True, exist_ok=True)
        head_target.mkdir(parents=True, exist_ok=True)

        # Use deterministic worktree paths under shared_target so Cargo's path-based
        # fingerprints stay stable across runs (crucial for local speed and rust-cache).
        need_head_worktree = not working_tree and head_sha != git_rev_parse(repo_root, "HEAD")
        base_wt = shared_target / "wt-base"
        head_wt = (shared_target / "wt-head") if need_head_worktree else repo_root
        created_worktrees: list[Path] = []
        try:
            for wt, rev in ([(base_wt, merge_base)] + ([(head_wt, head_sha)] if need_head_worktree else [])):
                if wt.exists():
                    run_cmd(["git", "worktree", "remove", "--force", str(wt)], cwd=repo_root, check=False)
                    if wt.exists():
                        shutil.rmtree(wt, ignore_errors=True)
                run_cmd(
                    ["git", "worktree", "add", "--detach", str(wt), rev],
                    cwd=repo_root,
                )
                created_worktrees.append(wt)
                _init_worktree_submodules(repo_root, wt)

            raw_default_diffs: dict[str, ApiDiff] = {}
            raw_feature_diffs: dict[str, ApiDiff] = {}

            for crate in audited_crates:
                in_base = crate in base_crates and base_crates[crate].is_lib
                in_head = crate in head_crates and head_crates[crate].is_lib

                base_def = (
                    dump_crate_public_api(
                        base_wt,
                        crate,
                        resolved_toolchain,
                        all_features=False,
                        target_dir=base_target,
                    )
                    if in_base
                    else []
                )
                head_def = (
                    dump_crate_public_api(
                        head_wt,
                        crate,
                        resolved_toolchain,
                        all_features=False,
                        target_dir=head_target,
                    )
                    if in_head
                    else []
                )
                raw_default_diffs[crate] = diff_public_api_lines(base_def, head_def)

                has_opt_feats = bool(
                    (in_base and base_crates[crate].non_default_features)
                    or (in_head and head_crates[crate].non_default_features)
                )
                if has_opt_feats:
                    base_all = (
                        dump_crate_public_api(
                            base_wt,
                            crate,
                            resolved_toolchain,
                            all_features=True,
                            target_dir=base_target,
                        )
                        if in_base
                        else []
                    )
                    head_all = (
                        dump_crate_public_api(
                            head_wt,
                            crate,
                            resolved_toolchain,
                            all_features=True,
                            target_dir=head_target,
                        )
                        if in_head
                        else []
                    )
                    base_feat_only = sorted(set(base_all) - set(base_def))
                    head_feat_only = sorted(set(head_all) - set(head_def))
                    raw_feature_diffs[crate] = diff_public_api_lines(base_feat_only, head_feat_only)
                else:
                    raw_feature_diffs[crate] = ApiDiff()

            # Deduplicate umbrella `pallas` re-exports already surfaced by sub-crates.
            if UMBRELLA_CRATE in raw_default_diffs:
                raw_default_diffs[UMBRELLA_CRATE] = deduplicate_umbrella_diff(
                    raw_default_diffs[UMBRELLA_CRATE], raw_default_diffs
                )
            if UMBRELLA_CRATE in raw_feature_diffs:
                combined_subcrate_diffs: dict[str, ApiDiff] = {}
                for k in set(raw_default_diffs) | set(raw_feature_diffs):
                    if k == UMBRELLA_CRATE:
                        continue
                    d_def = raw_default_diffs.get(k, ApiDiff())
                    d_feat = raw_feature_diffs.get(k, ApiDiff())
                    combined_subcrate_diffs[k] = ApiDiff(
                        removed=d_def.removed + d_feat.removed,
                        changed=d_def.changed + d_feat.changed,
                        added=d_def.added + d_feat.added,
                    )
                raw_feature_diffs[UMBRELLA_CRATE] = deduplicate_umbrella_diff(
                    raw_feature_diffs[UMBRELLA_CRATE], combined_subcrate_diffs
                )

            for crate in audited_crates:
                if crate in experimental_crates:
                    experimental_default_api[crate] = raw_default_diffs[crate]
                    experimental_feature_api[crate] = raw_feature_diffs[crate]
                else:
                    stable_default_api[crate] = raw_default_diffs[crate]
                    stable_feature_api[crate] = raw_feature_diffs[crate]

            stable_crates_for_semver = [
                c for c in audited_crates if c not in experimental_crates and c in base_crates and c in head_crates
            ]
            semver_findings, semver_note = run_semver_checks(
                head_wt,
                merge_base,
                stable_crates_for_semver,
                semver_mode,
            )
            if semver_note:
                notes.append(semver_note)
        finally:
            for wt in reversed(created_worktrees):
                run_cmd(["git", "worktree", "remove", "--force", str(wt)], cwd=repo_root, check=False)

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
        stable_default_api=stable_default_api,
        stable_feature_api=stable_feature_api,
        experimental_default_api=experimental_default_api,
        experimental_feature_api=experimental_feature_api,
        semver_findings=semver_findings,
        wire_findings=wire_findings,
        cargo_findings=cargo_findings,
        notes=notes,
    )

    if pr_body is not None:
        report.pr_body_check = validate_pr_body(
            pr_body,
            surface_changed=report.has_any_surface_change,
        )

    return report


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="surface-audit",
        description="Audit public Rust API, wire/CBOR, and Cargo contract surface changes for Pallas.",
    )
    parser.add_argument(
        "--base",
        help="Base git ref/SHA to diff against via merge-base (default: upstream/main, origin/main, or main).",
    )
    parser.add_argument(
        "--head",
        default="HEAD",
        help="Head git ref/SHA to audit (default: HEAD).",
    )
    parser.add_argument(
        "--working-tree",
        action="store_true",
        help="Audit uncommitted working tree changes against merge-base(base, HEAD).",
    )
    parser.add_argument(
        "--no-rustdoc",
        action="store_true",
        help="Skip cargo-public-api / rustdoc JSON diffing (fast wire + Cargo + PR-body check only).",
    )
    parser.add_argument(
        "--direct-only",
        action="store_true",
        help="Audit only directly touched crates instead of expanding to workspace reverse-dependencies.",
    )
    parser.add_argument(
        "--toolchain",
        help="Rust nightly toolchain for cargo-public-api (e.g. nightly-2026-05-25).",
    )
    parser.add_argument(
        "--semver-checks",
        choices=("auto", "always", "never"),
        default="auto",
        help="Run cargo-semver-checks on touched stable crates (default: auto).",
    )
    parser.add_argument(
        "--experimental-crates",
        default=",".join(sorted(DEFAULT_EXPERIMENTAL_CRATES)),
        help="Comma-separated list of experimental crates separated into Bucket 2b (default: pallas-network2).",
    )
    parser.add_argument(
        "--target-dir",
        type=Path,
        help="Shared CARGO_TARGET_DIR for rustdoc JSON generation.",
    )
    parser.add_argument(
        "--pr-body-file",
        type=Path,
        help="Path to a file containing the PR description markdown to validate.",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Exit 1 when PR justification is missing (also enabled via SURFACE_AUDIT_STRICT=1).",
    )
    parser.add_argument(
        "--markdown-out",
        type=Path,
        help="Write rendered Markdown report to this file.",
    )
    parser.add_argument(
        "--comment-out",
        type=Path,
        help=f"Write comment-safe truncated Markdown (< {GITHUB_COMMENT_LIMIT} chars) to this file.",
    )
    parser.add_argument(
        "--json-out",
        type=Path,
        help="Write machine-readable JSON report to this file.",
    )
    parser.add_argument(
        "--quiet",
        action="store_true",
        help="Do not print the Markdown report to stdout.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        repo_root = git_repo_root(Path.cwd())
        base_ref = args.base or resolve_default_base(repo_root)
        experimental = frozenset(
            c.strip() for c in args.experimental_crates.split(",") if c.strip()
        )
        pr_body: str | None = None
        if args.pr_body_file is not None:
            pr_body = args.pr_body_file.read_text(encoding="utf-8")

        report = run_audit(
            repo_root=repo_root,
            base_ref=base_ref,
            head_ref=args.head,
            working_tree=args.working_tree,
            no_rustdoc=args.no_rustdoc,
            direct_only=args.direct_only,
            toolchain=args.toolchain,
            semver_mode=args.semver_checks,
            experimental_crates=experimental,
            pr_body=pr_body,
            target_dir=args.target_dir,
        )

        full_md = render_markdown(report)
        if args.markdown_out is not None:
            args.markdown_out.parent.mkdir(parents=True, exist_ok=True)
            args.markdown_out.write_text(full_md, encoding="utf-8")
        if args.comment_out is not None:
            args.comment_out.parent.mkdir(parents=True, exist_ok=True)
            args.comment_out.write_text(
                truncate_markdown(full_md, max_chars=SAFE_COMMENT_LIMIT, base_ref=base_ref),
                encoding="utf-8",
            )
        if args.json_out is not None:
            args.json_out.parent.mkdir(parents=True, exist_ok=True)
            args.json_out.write_text(
                json.dumps(report.to_dict(), indent=2) + "\n",
                encoding="utf-8",
            )
        if not args.quiet:
            sys.stdout.write(full_md)

        strict = args.strict or os.environ.get("SURFACE_AUDIT_STRICT", "").strip().lower() in {
            "1",
            "true",
            "yes",
        }
        if strict and report.pr_body_check.checked and not report.pr_body_check.passed:
            return EXIT_POLICY_FAILURE
        return EXIT_OK
    except AuditToolError as exc:
        sys.stderr.write(f"surface-audit error: {exc}\n")
        return EXIT_TOOL_ERROR
    except Exception as exc:  # pragma: no cover - defensive top-level trap
        sys.stderr.write(f"surface-audit unexpected error: {exc}\n")
        return EXIT_TOOL_ERROR


if __name__ == "__main__":
    raise SystemExit(main())
