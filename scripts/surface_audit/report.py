"""Markdown report rendering and comment-safe truncation."""

from __future__ import annotations

from .models import (
    COMMENT_MARKER,
    GITHUB_COMMENT_LIMIT,
    SAFE_COMMENT_LIMIT,
    ApiDiff,
    AuditReport,
)


def _bucket_counts(diffs: dict[str, ApiDiff]) -> tuple[int, int, int]:
    return (
        sum(len(d.removed) for d in diffs.values()),
        sum(len(d.changed) for d in diffs.values()),
        sum(len(d.added) for d in diffs.values()),
    )


def _render_item_block(heading: str, items: list[str], prefix: str, limit: int) -> list[str]:
    if not items:
        return []
    out = [f"**{heading}:**", "```rust", *(f"{prefix} {item}" for item in items[:limit])]
    if len(items) > limit:
        out.append(f"// ... and {len(items) - limit} more")
    out.append("```")
    return out


def _render_api_bucket_md(title: str, diffs: dict[str, ApiDiff], *, limit: int = 40) -> list[str]:
    non_empty = {k: v for k, v in sorted(diffs.items()) if not v.is_empty}
    if not non_empty:
        return []

    lines = [f"### {title}", ""]
    for crate, d in non_empty.items():
        parts = [p for p in (f"-{len(d.removed)} removed" if d.removed else "", f"~{len(d.changed)} changed" if d.changed else "", f"+{len(d.added)} added" if d.added else "") if p]
        lines.append(f"<details><summary><code>{crate}</code> ({', '.join(parts)})</summary>")
        lines.append("")
        lines.extend(_render_item_block("Removed (breaking)", d.removed, "-", limit))
        if d.changed:
            lines.extend(["**Changed (breaking):**", "```rust"])
            for old, new in d.changed[:limit]:
                lines.extend([f"- {old}", f"+ {new}"])
            if len(d.changed) > limit:
                lines.append(f"// ... and {len(d.changed) - limit} more changed items")
            lines.append("```")
        lines.extend(_render_item_block("Added (additive)", d.added, "+", limit))
        if d.omitted_added_auto_traits:
            lines.append(f"*Omitted {d.omitted_added_auto_traits} added auto-trait impl(s) (`Send`/`Sync`/`Unpin`/etc.).*")
        lines.extend(["</details>", ""])
    return lines


def render_markdown(report: AuditReport, *, max_chars: int | None = None) -> str:
    if not report.has_any_surface_change:
        headline = "**No public surface changes detected** (internal / tests / docs / examples only)."
    elif report.has_stable_breaking:
        headline = "**Breaking change detected** on stable default-feature public surface."
    elif report.has_stable_default:
        headline = "**Additive stable default-feature Rust API changes detected.**"
    else:
        headline = "**No stable default-feature Rust API changes**; surface impact is scoped to feature-gated, experimental, wire, or Cargo contracts."

    wt_note = " *(+ working tree)*" if report.working_tree else ""
    crates_md = ", ".join(f"`{c}`" for c in report.audited_crates) if report.audited_crates else "_none_"
    labels_md = ", ".join(f"`{lbl}`" for lbl in report.recommended_labels())

    rem, chg, add = _bucket_counts(report.stable_default_api)
    f_rem, f_chg, f_add = _bucket_counts(report.stable_feature_api)
    e_def, e_feat = _bucket_counts(report.experimental_default_api), _bucket_counts(report.experimental_feature_api)

    if not report.rustdoc_enabled:
        rows = [
            ("1. Stable Default-Feature Rust API", "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"),
            ("2a. Feature-Gated / `unstable` Rust API", "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"),
            ("2b. Experimental (`pallas-network2`) API", "Skipped (`--no-rustdoc`)", "Rustdoc API diff disabled"),
        ]
    else:
        b1_crates = sum(1 for d in report.stable_default_api.values() if not d.is_empty)
        b1 = ("Breaking", f"-{rem} removed, ~{chg} changed, +{add} added") if (rem or chg) else (
            ("Additive", f"+{add} added across {b1_crates} crate(s)") if add else ("None", "No default-feature API changes")
        )
        b2a = ("Changed", f"-{f_rem} removed, ~{f_chg} changed, +{f_add} added (`--all-features` delta)") if (f_rem or f_chg or f_add) else ("None", "No feature-gated / `unstable` delta")
        b2b = ("Changed", f"default: -{e_def[0]}/~{e_def[1]}/+{e_def[2]}; feature-gated: -{e_feat[0]}/~{e_feat[1]}/+{e_feat[2]}") if (sum(e_def) + sum(e_feat)) else ("None", "No `pallas-network2` API changes")
        rows = [
            ("1. Stable Default-Feature Rust API", *b1),
            ("2a. Feature-Gated / `unstable` Rust API", *b2a),
            ("2b. Experimental (`pallas-network2`) API", *b2b),
        ]

    rows.append(
        ("3. Wire / CBOR / Protocol Contracts", "Changed", f"{len(report.wire_findings)} wire/codec file(s) modified")
        if report.wire_findings
        else ("3. Wire / CBOR / Protocol Contracts", "None", "No wire/CBOR/protocol codec files touched")
    )
    rows.append(
        ("4. Cargo / Packaging Contracts", "Changed", f"{len(report.cargo_findings)} Cargo contract change(s)")
        if report.cargo_findings
        else ("4. Cargo / Packaging Contracts", "None", "No feature/dependency/MSRV/patch changes")
    )

    lines = [
        COMMENT_MARKER,
        "## Public Surface Audit",
        "",
        headline,
        "",
        f"- **Range:** `merge-base({report.base_ref}, {report.head_ref})` = `{report.merge_base[:10]}` -> `{report.head_sha[:10]}`{wt_note}",
        f"- **Audited crates:** {crates_md}",
        f"- **Suggested labels:** {labels_md}",
        "",
        "| Bucket | Status | Details |",
        "| --- | --- | --- |",
        *(f"| {name} | **{status}** | {detail} |" for name, status, detail in rows),
        "",
    ]

    lines.extend(_render_api_bucket_md("1. Stable Default-Feature Rust API", report.stable_default_api))
    lines.extend(_render_api_bucket_md("2a. Feature-Gated / `unstable` Rust API (`--all-features` delta)", report.stable_feature_api))
    if report.has_experimental:
        lines.extend(_render_api_bucket_md("2b. Experimental (`pallas-network2`) — Default Features", report.experimental_default_api))
        lines.extend(_render_api_bucket_md("2b. Experimental (`pallas-network2`) — Feature-Gated Delta", report.experimental_feature_api))

    if report.wire_findings:
        lines.extend(["### 3. Wire / CBOR / Protocol Contracts", ""])
        for wf in report.wire_findings:
            sigs = ", ".join(f"`{s}`" for s in wf.signals)
            lines.append(f"- `{wf.path}` ({wf.category}; +{wf.added_lines}/-{wf.removed_lines} code lines; {sigs})")
        lines.append("")

    if report.cargo_findings:
        lines.extend(["### 4. Cargo / Packaging Contracts", ""])
        lines.extend(f"- `{cf.manifest}` (`{cf.kind}`): {cf.detail}" for cf in report.cargo_findings)
        lines.append("")

    if report.notes:
        lines.extend(["### Notes", "", *(f"- {note}" for note in report.notes), ""])

    lines.append(f"_Run locally to inspect or shrink public surface:_ `./scripts/surface-audit --base {report.base_ref}`")
    rendered = "\n".join(lines).rstrip() + "\n"
    return truncate_markdown(rendered, max_chars=max_chars, base_ref=report.base_ref) if max_chars is not None else rendered


def truncate_markdown(markdown: str, *, max_chars: int = SAFE_COMMENT_LIMIT, base_ref: str = "upstream/main") -> str:
    if len(markdown) <= max_chars:
        return markdown
    footer = (
        "\n\n---\n"
        f"> Report truncated to stay under GitHub's {GITHUB_COMMENT_LIMIT:,}-character comment limit.\n"
        "> See the workflow job summary (`$GITHUB_STEP_SUMMARY`) for the full report, "
        f"or run `./scripts/surface-audit --base {base_ref}` locally.\n"
    )
    cut = markdown[: max(0, max_chars - len(footer))]
    if "\n" in cut:
        cut = cut.rsplit("\n", 1)[0]
    if cut.count("```") % 2 == 1:
        cut += "\n```"
    open_details = cut.count("<details>") - cut.count("</details>")
    if open_details > 0:
        cut += "\n" + ("</details>\n" * open_details)
    return cut.rstrip() + footer
