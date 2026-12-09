"""Bucket 3 (wire/CBOR/protocol) and Bucket 4 (Cargo/packaging) contract checks."""

from __future__ import annotations

from pathlib import Path
import re
import tomllib
from typing import Any

from .git_workspace import TEST_ONLY_PATH_RE, read_file_at_rev, run_cmd
from .models import CargoFinding, CrateInfo, WireFinding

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
    r"#\[(?:n|b|cbor|tag)\s*\(|\b(?:minicbor|Encode|Decode|CborWrap|TagWrap|Nullable|"
    r"KeyValuePairs|NonEmptyKeyValuePairs|IndefList|DefList|MaybeIndefArray|Set|NonEmptySet)\b"
)
HUNK_HEADER_RE = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
CFG_TEST_RE = re.compile(r"^\s*#\[\s*cfg\s*\(\s*(?:test|all\([^)]*\btest\b[^)]*\))\s*\)\s*\]")


# ---------------------------------------------------------------------------
# Bucket 4: Cargo / Packaging Contracts
# ---------------------------------------------------------------------------


def _normalize_spec(spec: Any) -> Any:
    return {k: spec[k] for k in sorted(spec)} if isinstance(spec, dict) else spec


def _is_pure_release_internal_bump(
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
    return {k: v for k, v in old_spec.items() if k != "version"} == {k: v for k, v in new_spec.items() if k != "version"}


def _diff_dep_table(
    manifest: str,
    label: str,
    old_deps: dict[str, Any],
    new_deps: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    out: list[CargoFinding] = []
    for key in sorted(set(old_deps) | set(new_deps)):
        if key not in old_deps:
            out.append(CargoFinding(manifest, f"{label}-added", f"`{key}` = `{new_deps[key]}`"))
        elif key not in new_deps:
            out.append(CargoFinding(manifest, f"{label}-removed", f"`{key}` (was `{old_deps[key]}`)"))
        else:
            old_norm, new_norm = _normalize_spec(old_deps[key]), _normalize_spec(new_deps[key])
            if old_norm != new_norm and not _is_pure_release_internal_bump(old_norm, new_norm, old_ws_ver, new_ws_ver):
                out.append(CargoFinding(manifest, f"{label}-changed", f"`{key}`: `{old_norm}` -> `{new_norm}`"))
    return out


def diff_root_manifest(
    old_data: dict[str, Any],
    new_data: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    manifest = "Cargo.toml"
    findings: list[CargoFinding] = []

    old_ws, new_ws = old_data.get("workspace", {}), new_data.get("workspace", {})
    old_members, new_members = set(old_ws.get("members", [])), set(new_ws.get("members", []))
    findings.extend(CargoFinding(manifest, "workspace-member-added", f"`{m}`") for m in sorted(new_members - old_members))
    findings.extend(CargoFinding(manifest, "workspace-member-removed", f"`{m}`") for m in sorted(old_members - new_members))

    old_pkg, new_pkg = old_ws.get("package", {}), new_ws.get("package", {})
    for field in ("rust-version", "edition", "license"):
        if old_pkg.get(field) != new_pkg.get(field):
            findings.append(CargoFinding(manifest, f"workspace-{field}", f"`{old_pkg.get(field)}` -> `{new_pkg.get(field)}`"))

    findings.extend(
        _diff_dep_table(manifest, "workspace-dependency", old_ws.get("dependencies", {}), new_ws.get("dependencies", {}), old_ws_ver, new_ws_ver)
    )

    old_patch, new_patch = old_data.get("patch", {}), new_data.get("patch", {})
    for reg in sorted(set(old_patch) | set(new_patch)):
        if isinstance(old_patch.get(reg, {}), dict) and isinstance(new_patch.get(reg, {}), dict):
            findings.extend(_diff_dep_table(manifest, f"patch.{reg}", old_patch.get(reg, {}), new_patch.get(reg, {}), old_ws_ver, new_ws_ver))
    return findings


def diff_crate_manifest(
    manifest: str,
    old_data: dict[str, Any],
    new_data: dict[str, Any],
    old_ws_ver: str | None,
    new_ws_ver: str | None,
) -> list[CargoFinding]:
    if not old_data and new_data:
        return [CargoFinding(manifest, "crate-added", f"`{new_data.get('package', {}).get('name', manifest)}`")]
    if old_data and not new_data:
        return [CargoFinding(manifest, "crate-removed", f"`{old_data.get('package', {}).get('name', manifest)}`")]

    findings: list[CargoFinding] = []
    old_pkg, new_pkg = old_data.get("package", {}), new_data.get("package", {})
    for field in ("publish", "rust-version", "edition"):
        if old_pkg.get(field) != new_pkg.get(field):
            findings.append(CargoFinding(manifest, f"package-{field}", f"`{old_pkg.get(field)}` -> `{new_pkg.get(field)}`"))

    old_feats, new_feats = old_data.get("features", {}), new_data.get("features", {})
    for feat in sorted(set(old_feats) | set(new_feats)):
        if feat not in old_feats:
            findings.append(CargoFinding(manifest, "feature-added", f"`{feat}` = `{new_feats[feat]}`"))
        elif feat not in new_feats:
            findings.append(CargoFinding(manifest, "feature-removed", f"`{feat}` (was `{old_feats[feat]}`)"))
        elif old_feats[feat] != new_feats[feat]:
            findings.append(CargoFinding(manifest, "feature-changed", f"`{feat}`: `{old_feats[feat]}` -> `{new_feats[feat]}`"))

    for section in ("dependencies", "build-dependencies"):
        findings.extend(_diff_dep_table(manifest, section, old_data.get(section, {}), new_data.get(section, {}), old_ws_ver, new_ws_ver))

    old_targets, new_targets = old_data.get("target", {}), new_data.get("target", {})
    for target in sorted(set(old_targets) | set(new_targets)):
        ot = old_targets.get(target) if isinstance(old_targets.get(target), dict) else {}
        nt = new_targets.get(target) if isinstance(new_targets.get(target), dict) else {}
        for section in ("dependencies", "build-dependencies"):
            findings.extend(_diff_dep_table(manifest, f"target.{target}.{section}", ot.get(section, {}), nt.get(section, {}), old_ws_ver, new_ws_ver))
    return findings


def diff_cargo_manifests(
    repo_root: Path,
    merge_base: str,
    head_rev: str | None,
    touched_files: list[str],
    base_crates: dict[str, CrateInfo],
    head_crates: dict[str, CrateInfo],
) -> list[CargoFinding]:
    """Structurally diff published Cargo.toml contracts, ignoring dev-deps and release bumps."""
    published = {"Cargo.toml"} | {
        f"{c.rel_dir}/Cargo.toml" for c in (*base_crates.values(), *head_crates.values()) if c.publish
    }
    touched = sorted(p for p in touched_files if p in published)
    if not touched:
        return []

    def _load(rev: str | None, path: str) -> dict[str, Any]:
        raw = read_file_at_rev(repo_root, rev, path)
        return tomllib.loads(raw.decode("utf-8")) if raw else {}

    old_ws_ver = _load(merge_base, "Cargo.toml").get("workspace", {}).get("package", {}).get("version")
    new_ws_ver = _load(head_rev, "Cargo.toml").get("workspace", {}).get("package", {}).get("version")

    findings: list[CargoFinding] = []
    for manifest in touched:
        old_data, new_data = _load(merge_base, manifest), _load(head_rev, manifest)
        if manifest == "Cargo.toml":
            findings.extend(diff_root_manifest(old_data, new_data, old_ws_ver, new_ws_ver))
        else:
            findings.extend(diff_crate_manifest(manifest, old_data, new_data, old_ws_ver, new_ws_ver))
    return findings


# ---------------------------------------------------------------------------
# Bucket 3: Wire / CBOR / Protocol Contracts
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


def cfg_test_line_ranges(source: str) -> list[tuple[int, int]]:
    """Return inclusive 1-based line ranges covered by top-level #[cfg(test)] items."""
    lines = source.splitlines()
    ranges: list[tuple[int, int]] = []
    i, n = 0, len(lines)
    while i < n:
        if not CFG_TEST_RE.match(lines[i]):
            i += 1
            continue
        start_line, brace_depth, saw_brace = i + 1, 0, False
        for j in range(i, n):
            code = lines[j].split("//", 1)[0]
            for ch in code:
                if ch == "{":
                    brace_depth += 1
                    saw_brace = True
                elif ch == "}":
                    brace_depth -= 1
            if (saw_brace and brace_depth <= 0) or (not saw_brace and code.rstrip().endswith(";") and j > i):
                ranges.append((start_line, j + 1))
                i = j + 1
                break
        else:
            ranges.append((start_line, n))
            break
    return ranges


def _in_ranges(lineno: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= lineno <= end for start, end in ranges)


def _extract_wire_signals(path: str, category: str, changed_code: list[str]) -> list[str]:
    joined = "\n".join(changed_code)
    signals: list[str] = []
    if path.endswith(".cddl"):
        signals.append("cddl-definition")
    if CBOR_SIGNAL_RE.search(joined):
        signals.append("cbor-codec-or-tags")
    if any(tok in category for tok in ("miniprotocol-wire", "multiplexer", "bearer")):
        signals.append("protocol-wire-codec")
    if "address-codec" in category:
        signals.append("address-encoding")
    return signals or ["wire-model-change"]


def detect_wire_findings(
    repo_root: Path,
    merge_base: str,
    head_sha: str,
    touched_files: list[str],
    *,
    working_tree: bool = False,
) -> list[WireFinding]:
    head_rev = None if working_tree else head_sha
    findings: list[WireFinding] = []
    for path in touched_files:
        category = match_wire_category(path)
        if category is None:
            continue

        diff_range = [merge_base] if working_tree else [f"{merge_base}..{head_sha}"]
        diff_text = run_cmd(["git", "diff", "--no-renames", "-U0", *diff_range, "--", path], cwd=repo_root).stdout

        # Untracked new file in --working-tree mode.
        if not diff_text and working_tree and (repo_root / path).is_file():
            text = (repo_root / path).read_text(encoding="utf-8", errors="replace")
            ranges = cfg_test_line_ranges(text) if path.endswith(".rs") else []
            added = [ln for idx, ln in enumerate(text.splitlines(), 1) if not _is_comment_or_blank(ln) and not _in_ranges(idx, ranges)]
            if added:
                findings.append(WireFinding(path, category, _extract_wire_signals(path, category, added), len(added), 0))
            continue

        base_ranges: list[tuple[int, int]] = []
        head_ranges: list[tuple[int, int]] = []
        if path.endswith(".rs"):
            if raw_base := read_file_at_rev(repo_root, merge_base, path):
                base_ranges = cfg_test_line_ranges(raw_base.decode("utf-8", errors="replace"))
            if raw_head := read_file_at_rev(repo_root, head_rev, path):
                head_ranges = cfg_test_line_ranges(raw_head.decode("utf-8", errors="replace"))

        added_code: list[str] = []
        removed_code: list[str] = []
        old_ln = new_ln = 0
        for raw in diff_text.splitlines():
            if m := HUNK_HEADER_RE.match(raw):
                old_ln, new_ln = int(m.group(1)), int(m.group(3))
            elif raw.startswith(("+++", "---")):
                continue
            elif raw.startswith("+"):
                if not _is_comment_or_blank(raw[1:]) and not _in_ranges(new_ln, head_ranges):
                    added_code.append(raw[1:])
                new_ln += 1
            elif raw.startswith("-"):
                if not _is_comment_or_blank(raw[1:]) and not _in_ranges(old_ln, base_ranges):
                    removed_code.append(raw[1:])
                old_ln += 1

        if added_code or removed_code:
            findings.append(
                WireFinding(
                    path,
                    category,
                    _extract_wire_signals(path, category, added_code + removed_code),
                    len(added_code),
                    len(removed_code),
                )
            )
    return findings
