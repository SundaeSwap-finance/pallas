"""Git helpers, temporary worktree management, and Cargo workspace crate scoping."""

from __future__ import annotations

from contextlib import contextmanager
from pathlib import Path
import re
import shutil
import subprocess
import tomllib
from typing import Any, Iterator

from .models import AuditToolError, CargoFinding, CrateInfo, UMBRELLA_CRATE

TEST_ONLY_PATH_RE = re.compile(
    r"(?:^|/)(?:tests|benches|examples|test_data)/|(?:^|/)tests\.rs$|\.md$"
)


def run_cmd(
    args: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    try:
        proc = subprocess.run(args, cwd=str(cwd), env=env, text=True, capture_output=True, check=False)
    except FileNotFoundError as exc:
        raise AuditToolError(f"required command not found: {args[0]}") from exc
    if check and proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise AuditToolError(f"command failed (exit {proc.returncode}): {' '.join(args)}\n{detail}")
    return proc


def git_repo_root(start: Path) -> Path:
    return Path(run_cmd(["git", "rev-parse", "--show-toplevel"], cwd=start).stdout.strip())


def resolve_default_base(repo_root: Path) -> str:
    for candidate in ("upstream/main", "origin/main", "main"):
        if run_cmd(["git", "rev-parse", "--verify", "--quiet", candidate], cwd=repo_root, check=False).returncode == 0:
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
    diff_range = [merge_base] if working_tree else [f"{merge_base}..{head_sha}"]
    proc = run_cmd(["git", "diff", "--name-only", "--no-renames", *diff_range], cwd=repo_root)
    files = [line.strip() for line in proc.stdout.splitlines() if line.strip()]
    if working_tree:
        untracked = run_cmd(["git", "ls-files", "--others", "--exclude-standard"], cwd=repo_root)
        files.extend(line.strip() for line in untracked.stdout.splitlines() if line.strip())
    return sorted(set(files))


def read_file_at_rev(repo_root: Path, rev: str | None, rel_path: str) -> bytes | None:
    if rev is None:
        full = repo_root / rel_path
        return full.read_bytes() if full.is_file() else None
    proc = subprocess.run(["git", "show", f"{rev}:{rel_path}"], cwd=str(repo_root), capture_output=True, check=False)
    return proc.stdout if proc.returncode == 0 else None


def path_exists_at_rev(repo_root: Path, rev: str | None, rel_path: str) -> bool:
    if rev is None:
        return (repo_root / rel_path).exists()
    return (
        subprocess.run(["git", "cat-file", "-e", f"{rev}:{rel_path}"], cwd=str(repo_root), capture_output=True, check=False).returncode
        == 0
    )


def _init_worktree_submodules(repo_root: Path, wt: Path) -> None:
    """Initialize worktree submodules from local clones when present."""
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
        if len(parts) == 2 and (repo_root / parts[1] / ".git").exists():
            run_cmd(
                ["git", "submodule", "update", "--init", "--reference", str(repo_root / parts[1]), "--", parts[1]],
                cwd=wt,
                check=False,
            )


@contextmanager
def checkout_worktrees(
    repo_root: Path,
    shared_target: Path,
    merge_base: str,
    head_sha: str,
    *,
    working_tree: bool,
) -> Iterator[tuple[Path, Path]]:
    """Checkout base (and head if not current HEAD) in deterministic worktree paths."""
    need_head_wt = not working_tree and head_sha != git_rev_parse(repo_root, "HEAD")
    base_wt = shared_target / "wt-base"
    head_wt = (shared_target / "wt-head") if need_head_wt else repo_root
    to_create = [(base_wt, merge_base)] + ([(head_wt, head_sha)] if need_head_wt else [])
    created: list[Path] = []
    try:
        for wt, rev in to_create:
            if wt.exists():
                run_cmd(["git", "worktree", "remove", "--force", str(wt)], cwd=repo_root, check=False)
                if wt.exists():
                    shutil.rmtree(wt, ignore_errors=True)
            run_cmd(["git", "worktree", "add", "--detach", str(wt), rev], cwd=repo_root)
            created.append(wt)
            _init_worktree_submodules(repo_root, wt)
        yield base_wt, head_wt
    finally:
        for wt in reversed(created):
            run_cmd(["git", "worktree", "remove", "--force", str(wt)], cwd=repo_root, check=False)


def _extract_workspace_deps(manifest: dict[str, Any], member_names: set[str]) -> tuple[str, ...]:
    deps: set[str] = set()
    tables: list[dict[str, Any]] = [manifest]
    tables.extend(v for v in manifest.get("target", {}).values() if isinstance(v, dict))
    for table in tables:
        for section in ("dependencies", "build-dependencies"):
            for dep_key, dep_val in table.get(section, {}).items():
                dep_name = dep_val.get("package", dep_key) if isinstance(dep_val, dict) else dep_key
                if dep_name in member_names:
                    deps.add(dep_name)
    return tuple(sorted(deps))


def load_workspace_crates(repo_root: Path, rev: str | None) -> dict[str, CrateInfo]:
    raw_root = read_file_at_rev(repo_root, rev, "Cargo.toml")
    if raw_root is None:
        return {}
    members = tomllib.loads(raw_root.decode("utf-8")).get("workspace", {}).get("members", [])

    parsed: list[tuple[str, dict[str, Any]]] = []
    member_names: set[str] = set()
    for rel_dir in members:
        raw_manifest = read_file_at_rev(repo_root, rev, f"{rel_dir}/Cargo.toml")
        if raw_manifest is None:
            continue
        data = tomllib.loads(raw_manifest.decode("utf-8"))
        name = data.get("package", {}).get("name")
        if name:
            parsed.append((rel_dir, data))
            member_names.add(name)

    crates: dict[str, CrateInfo] = {}
    for rel_dir, data in parsed:
        pkg = data["package"]
        name = pkg["name"]
        pub_val = pkg.get("publish", True)
        publish = bool(pub_val) if isinstance(pub_val, bool) else len(pub_val) > 0
        is_lib = "lib" in data or path_exists_at_rev(repo_root, rev, f"{rel_dir}/src/lib.rs")
        features = {
            str(k): [str(x) for x in v] if isinstance(v, list) else []
            for k, v in data.get("features", {}).items()
        }
        crates[name] = CrateInfo(
            name=name,
            rel_dir=rel_dir,
            publish=publish,
            is_lib=is_lib,
            features=features,
            workspace_deps=_extract_workspace_deps(data, member_names),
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
    all_crates = {**base_crates, **head_crates}
    published_libs = {name for name, info in all_crates.items() if info.publish and info.is_lib}
    dir_to_crate = sorted(
        ((info.rel_dir.rstrip("/") + "/", name) for name, info in all_crates.items()),
        key=lambda item: len(item[0]),
        reverse=True,
    )
    cargo_manifests = {f.manifest for f in cargo_findings}

    directly_touched: set[str] = set()
    for path in touched_files:
        if path == "Cargo.toml":
            if "Cargo.toml" in cargo_manifests:
                directly_touched.update(published_libs)
            continue
        for prefix, crate_name in dir_to_crate:
            if not path.startswith(prefix):
                continue
            rel_inside = path[len(prefix) :]
            if TEST_ONLY_PATH_RE.search(rel_inside):
                break
            if rel_inside == "Cargo.toml" and path not in cargo_manifests:
                break  # Dev-dependency or metadata-only edit.
            if crate_name in published_libs:
                directly_touched.add(crate_name)
            break

    if direct_only:
        return sorted(directly_touched)

    # Expand to non-dev workspace reverse-dependencies, skipping automatic expansion into
    # the `pallas` umbrella crate (it only glob-re-exports sub-crates already audited directly).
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
