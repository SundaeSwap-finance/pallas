"""Buckets 1, 2a, 2b: compiler-resolved Rust public API diffing via cargo-public-api."""

from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import tomllib

from .git_workspace import run_cmd
from .models import ApiDiff, AuditToolError, CrateInfo

AUTO_TRAIT_RE = re.compile(
    r"^impl(?:<[^>]+>)?\s+(?:unsafe\s+)?!?core::(?:"
    r"marker::(?:Send|Sync|Unpin|UnsafeUnpin|Freeze|StructuralPartialEq)|"
    r"panic::(?:unwind_safe::)?(?:UnwindSafe|RefUnwindSafe)"
    r")\s+for\s+"
)


def api_item_key(line: str) -> str:
    """Canonical identity key so signature/type edits pair cleanly as `changed`."""
    s = line.strip()
    if s.startswith("impl"):
        return s

    # Functions/methods (including generic receivers and `<Type as Trait>::method`).
    if m := re.match(r"^(pub\s+(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\"[^\"]+\"\s+)?fn\s+)(.+?)\(", s):
        prefix, fn_path = m.group(1), m.group(2).strip()
        if "::" in fn_path:
            head_part, last_seg = fn_path.rsplit("::", 1)
            fn_path = f"{head_part}::{re.sub(r'<.*>$', '', last_seg)}"
        else:
            fn_path = re.sub(r"<.*>$", "", fn_path)
        return f"fn:{prefix}{fn_path}"

    # Struct fields: `pub crate::Foo<T>::field: Type`
    if m := re.match(r"^(pub\s+[^\s(]+::[A-Za-z_][A-Za-z0-9_]*)\s*:", s):
        return f"field:{m.group(1)}"

    # Types / structs / enums / traits / mods / consts / statics / macros
    if m := re.match(r"^(pub\s+(?:mod|struct|enum|union|trait|unsafe\s+trait|type|const|static|macro)\s+[A-Za-z0-9_:]+)", s):
        return f"item:{m.group(1)}"

    # Enum variants
    if m := re.match(r"^(pub\s+[A-Za-z0-9_:]+)(?:\(|$|\s*=)", s):
        return f"variant:{m.group(1)}"

    return s


def diff_public_api_lines(base_lines: list[str], head_lines: list[str]) -> ApiDiff:
    """Compute removed / changed / added diff between two cargo-public-api dumps."""
    base_set, head_set = set(base_lines), set(head_lines)
    rem_by_key: dict[str, list[str]] = {}
    add_by_key: dict[str, list[str]] = {}
    for line in sorted(base_set - head_set):
        rem_by_key.setdefault(api_item_key(line), []).append(line)
    for line in sorted(head_set - base_set):
        add_by_key.setdefault(api_item_key(line), []).append(line)

    diff = ApiDiff()
    for key in sorted(set(rem_by_key) | set(add_by_key)):
        rems, adds = rem_by_key.get(key, []), add_by_key.get(key, [])
        if len(rems) == 1 and len(adds) == 1:
            diff.changed.append((rems[0], adds[0]))
            continue
        diff.removed.extend(rems)
        for line in adds:
            if AUTO_TRAIT_RE.match(line):
                diff.omitted_added_auto_traits += 1
            else:
                diff.added.append(line)

    # Show primary declarations (pub mod/struct/enum/trait/fn/...) ahead of `impl` blocks.
    sort_key = lambda line: (1 if line.startswith("impl") else 0, line)
    diff.removed.sort(key=sort_key)
    diff.changed.sort(key=lambda pair: sort_key(pair[0]))
    diff.added.sort(key=sort_key)
    return diff


def detect_nightly_toolchain(repo_root: Path, requested: str | None) -> str:
    if requested:
        return requested
    if env_tc := os.environ.get("SURFACE_AUDIT_TOOLCHAIN"):
        return env_tc

    installed = [
        line.split()[0]
        for line in run_cmd(["rustup", "toolchain", "list"], cwd=repo_root, check=False).stdout.splitlines()
        if line.strip()
    ]
    for tc in installed:
        if tc.startswith("nightly-2026-05-25"):
            return "nightly-2026-05-25"

    rt_file = repo_root / "rust-toolchain.toml"
    if rt_file.is_file():
        channel = tomllib.loads(rt_file.read_text(encoding="utf-8")).get("toolchain", {}).get("channel", "")
        if channel.startswith("nightly") and any(tc.startswith(channel) for tc in installed):
            return channel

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
    cmd = ["cargo", f"+{toolchain}", "public-api", "-p", crate, "-s", "--color=never"]
    if all_features:
        cmd.append("--all-features")
    env = {**os.environ, "CARGO_TARGET_DIR": str(target_dir)}
    proc = run_cmd(cmd, cwd=workspace_dir, env=env)
    return [line for line in proc.stdout.splitlines() if line.strip()]


def audit_crate_api(
    crate: str,
    *,
    base_wt: Path,
    head_wt: Path,
    base_target: Path,
    head_target: Path,
    base_info: CrateInfo | None,
    head_info: CrateInfo | None,
    toolchain: str,
) -> tuple[ApiDiff, ApiDiff]:
    """Return (default_api_diff, feature_gated_delta_diff) for a single crate."""
    in_base = base_info is not None and base_info.is_lib
    in_head = head_info is not None and head_info.is_lib

    base_def = dump_crate_public_api(base_wt, crate, toolchain, all_features=False, target_dir=base_target) if in_base else []
    head_def = dump_crate_public_api(head_wt, crate, toolchain, all_features=False, target_dir=head_target) if in_head else []
    default_diff = diff_public_api_lines(base_def, head_def)

    has_opt_feats = bool((in_base and base_info.non_default_features) or (in_head and head_info.non_default_features))
    if not has_opt_feats:
        return default_diff, ApiDiff()

    base_all = dump_crate_public_api(base_wt, crate, toolchain, all_features=True, target_dir=base_target) if in_base else []
    head_all = dump_crate_public_api(head_wt, crate, toolchain, all_features=True, target_dir=head_target) if in_head else []
    feature_diff = diff_public_api_lines(sorted(set(base_all) - set(base_def)), sorted(set(head_all) - set(head_def)))
    return default_diff, feature_diff
