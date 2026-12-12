"""Data models and constants for the Pallas public surface auditor."""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any

EXIT_OK = 0
EXIT_POLICY_FAILURE = 1
EXIT_TOOL_ERROR = 2

GITHUB_COMMENT_LIMIT = 65_536
SAFE_COMMENT_LIMIT = 60_000
COMMENT_MARKER = "<!-- pallas-surface-audit -->"

DEFAULT_EXPERIMENTAL_CRATES = frozenset({"pallas-network2"})
UMBRELLA_CRATE = "pallas"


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
        }


@dataclass(frozen=True)
class WireFinding:
    path: str
    category: str
    signals: list[str]
    added_lines: int
    removed_lines: int


@dataclass(frozen=True)
class CargoFinding:
    manifest: str
    kind: str
    detail: str


@dataclass(frozen=True)
class PrBodyCheck:
    checked: bool
    required: bool
    passed: bool
    status: str  # not-checked | not-required | ok | missing-section | missing-explanation | contradictory-checkbox
    message: str
    excerpt: str = ""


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
        return any(d.has_breaking for d in self.stable_default_api.values())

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
    def has_any_surface_change(self) -> bool:
        return (
            self.has_stable_default
            or self.has_feature_gated
            or self.has_experimental
            or bool(self.wire_findings)
            or bool(self.cargo_findings)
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
        if self.wire_findings:
            labels.append("surface:wire")
        if self.cargo_findings:
            labels.append("surface:cargo")
        return labels or ["surface:internal-only"]

    def to_dict(self) -> dict[str, Any]:
        def _non_empty(diffs: dict[str, ApiDiff]) -> dict[str, Any]:
            return {k: v.to_dict() for k, v in sorted(diffs.items()) if not v.is_empty}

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
                "wire_changed": bool(self.wire_findings),
                "cargo_changed": bool(self.cargo_findings),
                "recommended_labels": self.recommended_labels(),
            },
            "buckets": {
                "stable_default_api": _non_empty(self.stable_default_api),
                "stable_feature_api": _non_empty(self.stable_feature_api),
                "experimental_default_api": _non_empty(self.experimental_default_api),
                "experimental_feature_api": _non_empty(self.experimental_feature_api),
                "wire_findings": [asdict(f) for f in self.wire_findings],
                "cargo_findings": [asdict(f) for f in self.cargo_findings],
            },
            "pr_body_check": asdict(self.pr_body_check),
            "notes": self.notes,
        }
