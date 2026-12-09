#!/usr/bin/env python3
"""Unit and git-integration tests for scripts/surface_audit.py."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

import surface_audit as sa  # noqa: E402


class TestApiDiffAndDeduplication(unittest.TestCase):
    def test_diff_removed_changed_added_and_auto_traits(self) -> None:
        base = [
            "pub struct pallas_math::Fixed",
            "pub fn pallas_math::Fixed::add(&self, x: u32) -> u32",
            "pub fn pallas_math::old_helper() -> bool",
            "impl core::marker::Send for pallas_math::Fixed",
            "impl core::marker::Sync for pallas_math::Fixed",
        ]
        head = [
            "pub struct pallas_math::Fixed",
            "pub fn pallas_math::Fixed::add(&self, x: u64) -> u64",
            "pub struct pallas_math::NewType",
            "impl core::marker::Send for pallas_math::Fixed",
            # Note: Sync removed from Fixed -> MUST be kept as breaking!
            "impl core::marker::Send for pallas_math::NewType",
            "impl core::marker::Sync for pallas_math::NewType",
            "impl<'a> core::panic::unwind_safe::UnwindSafe for pallas_math::NewType",
            "impl core::clone::Clone for pallas_math::NewType",
        ]
        diff = sa.diff_public_api_lines(base, head)

        self.assertEqual(
            diff.removed,
            [
                "pub fn pallas_math::old_helper() -> bool",
                "impl core::marker::Sync for pallas_math::Fixed",
            ],
        )
        self.assertEqual(
            diff.changed,
            [
                (
                    "pub fn pallas_math::Fixed::add(&self, x: u32) -> u32",
                    "pub fn pallas_math::Fixed::add(&self, x: u64) -> u64",
                )
            ],
        )
        self.assertEqual(
            diff.added,
            [
                "pub struct pallas_math::NewType",
                "impl core::clone::Clone for pallas_math::NewType",
            ],
        )
        self.assertEqual(diff.omitted_added_auto_traits, 3)
        self.assertTrue(diff.has_breaking)
        self.assertTrue(diff.has_additive)

    def test_generic_and_trait_method_signature_changes_pair_as_changed(self) -> None:
        base = [
            "pub fn pallas_codec::Wrap<T>::map<U>(self, f: fn(T) -> U) -> Wrap<U>",
            "pub fn <pallas_codec::Wrap<T> as core::convert::TryFrom<u8>>::try_from(value: u8) -> Result<Self, ()>",
            "pub pallas_codec::Wrap<T>::inner: T",
        ]
        head = [
            "pub fn pallas_codec::Wrap<T>::map<U: Clone>(self, f: fn(T) -> U) -> Wrap<U>",
            "pub fn <pallas_codec::Wrap<T> as core::convert::TryFrom<u8>>::try_from(value: u8) -> Result<Self, Error>",
            "pub pallas_codec::Wrap<T>::inner: Option<T>",
        ]
        diff = sa.diff_public_api_lines(base, head)
        self.assertEqual(diff.removed, [])
        self.assertEqual(diff.added, [])
        self.assertEqual(len(diff.changed), 3)

    def test_feature_gated_delta_math(self) -> None:
        base_def = ["pub struct pallas_primitives::conway::Tx"]
        base_all = base_def + ["pub struct pallas_primitives::dijkstra::OldDraft"]

        head_def = base_def + ["pub struct pallas_primitives::conway::NewDefault"]
        head_all = head_def + [
            "pub struct pallas_primitives::dijkstra::OldDraft",
            "pub struct pallas_primitives::dijkstra::NewUnstable",
        ]

        def_diff = sa.diff_public_api_lines(base_def, head_def)
        feat_diff = sa.diff_public_api_lines(
            sorted(set(base_all) - set(base_def)),
            sorted(set(head_all) - set(head_def)),
        )

        self.assertEqual(def_diff.added, ["pub struct pallas_primitives::conway::NewDefault"])
        self.assertFalse(def_diff.has_breaking)
        self.assertEqual(feat_diff.added, ["pub struct pallas_primitives::dijkstra::NewUnstable"])
        self.assertFalse(feat_diff.has_breaking)

    def test_umbrella_deduplication_preserves_direct_umbrella_changes(self) -> None:
        prim_diff = sa.ApiDiff(
            added=["pub struct pallas_primitives::conway::Foo"],
            removed=["pub fn pallas_primitives::conway::bar()"],
        )
        umbrella_diff = sa.ApiDiff(
            added=[
                "pub struct pallas::ledger::primitives::conway::Foo",
                "pub mod pallas::brand_new_module",
            ],
            removed=["pub fn pallas::ledger::primitives::conway::bar()"],
        )
        deduped = sa.deduplicate_umbrella_diff(
            umbrella_diff,
            {"pallas-primitives": prim_diff, "pallas": umbrella_diff},
        )
        self.assertEqual(deduped.added, ["pub mod pallas::brand_new_module"])
        self.assertEqual(deduped.removed, [])
        self.assertEqual(deduped.umbrella_reexported_added, 1)
        self.assertEqual(deduped.umbrella_reexported_removed, 1)


class TestAffectedCrateResolution(unittest.TestCase):
    def setUp(self) -> None:
        self.crates = {
            "pallas-codec": sa.CrateInfo("pallas-codec", "pallas-codec", True, True, {}, ()),
            "pallas-primitives": sa.CrateInfo(
                "pallas-primitives", "pallas-primitives", True, True, {"unstable": []}, ("pallas-codec",)
            ),
            "pallas-traverse": sa.CrateInfo(
                "pallas-traverse", "pallas-traverse", True, True, {"unstable": []}, ("pallas-primitives",)
            ),
            "pallas-math": sa.CrateInfo("pallas-math", "pallas-math", True, True, {}, ()),
            "pallas": sa.CrateInfo(
                "pallas", "pallas", True, True, {"unstable": []}, ("pallas-codec", "pallas-primitives", "pallas-traverse")
            ),
            "leios-tui": sa.CrateInfo("leios-tui", "examples/leios-tui", False, False, {}, ("pallas-primitives",)),
        }

    def test_tests_docs_and_examples_trigger_no_crates(self) -> None:
        touched = [
            "pallas-primitives/tests/stable_codec.rs",
            "pallas-primitives/src/dijkstra/tests.rs",
            "pallas-primitives/README.md",
            "examples/leios-tui/src/main.rs",
            "test_data/conway1.block",
            "CHANGELOG.md",
        ]
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates, []),
            [],
        )

    def test_reverse_dependency_expansion(self) -> None:
        touched = ["pallas-primitives/src/conway/model.rs"]
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates, []),
            ["pallas-primitives", "pallas-traverse"],
        )
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates, [], direct_only=True),
            ["pallas-primitives"],
        )
        # Direct edit to umbrella `pallas` still audits `pallas`.
        self.assertEqual(
            sa.compute_affected_crates(["pallas/src/lib.rs"], self.crates, self.crates, []),
            ["pallas"],
        )

    def test_isolated_crate_does_not_expand(self) -> None:
        touched = ["pallas-math/src/lib.rs"]
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates, []),
            ["pallas-math"],
        )

    def test_root_cargo_release_bump_does_not_trigger_all_crates(self) -> None:
        self.assertEqual(
            sa.compute_affected_crates(["Cargo.toml"], self.crates, self.crates, []),
            [],
        )
        # Dev-dependency-only crate Cargo.toml change (no cargo_findings) triggers 0 crates.
        self.assertEqual(
            sa.compute_affected_crates(["pallas-codec/Cargo.toml"], self.crates, self.crates, []),
            [],
        )
        findings = [sa.CargoFinding("Cargo.toml", "workspace-rust-version", "`1.88` -> `1.97`")]
        self.assertEqual(
            sa.compute_affected_crates(["Cargo.toml"], self.crates, self.crates, findings),
            ["pallas", "pallas-codec", "pallas-math", "pallas-primitives", "pallas-traverse"],
        )


class TestCargoContractDiff(unittest.TestCase):
    def test_pure_release_version_bump_is_filtered_out(self) -> None:
        old_root = {
            "workspace": {
                "members": ["pallas-codec", "pallas-primitives"],
                "package": {"version": "1.5.1", "rust-version": "1.88", "edition": "2024"},
                "dependencies": {
                    "hex": "0.4.3",
                    "pallas-codec": {"version": "=1.5.1", "path": "pallas-codec"},
                },
            }
        }
        new_root = {
            "workspace": {
                "members": ["pallas-codec", "pallas-primitives"],
                "package": {"version": "1.5.2", "rust-version": "1.88", "edition": "2024"},
                "dependencies": {
                    "hex": "0.4.3",
                    "pallas-codec": {"version": "=1.5.2", "path": "pallas-codec"},
                },
            }
        }
        self.assertEqual(sa._diff_root_manifest(old_root, new_root, "1.5.1", "1.5.2"), [])

    def test_root_and_crate_contract_changes_detected(self) -> None:
        old_root = {
            "workspace": {
                "members": ["pallas-codec"],
                "package": {"version": "1.5.1", "rust-version": "1.88", "edition": "2024"},
                "dependencies": {"hex": "0.4.3"},
            }
        }
        new_root = {
            "workspace": {
                "members": ["pallas-codec", "pallas-new"],
                "package": {"version": "1.5.1", "rust-version": "1.97", "edition": "2024"},
                "dependencies": {"hex": "0.4.4"},
            },
            "patch": {"crates-io": {"minicbor": {"git": "https://example.com/minicbor"}}},
        }
        root_findings = sa._diff_root_manifest(old_root, new_root, "1.5.1", "1.5.1")
        kinds = {f.kind for f in root_findings}
        self.assertIn("workspace-member-added", kinds)
        self.assertIn("workspace-rust-version", kinds)
        self.assertIn("workspace-dependency-changed", kinds)
        self.assertIn("patch.crates-io-added", kinds)

        old_crate = {
            "package": {"name": "pallas-validate", "publish": True},
            "features": {"phase2": ["amaru-uplc"]},
            "dependencies": {"pallas-codec": {"workspace": True}},
            "dev-dependencies": {"hex": "0.4.3"},
        }
        new_crate = {
            "package": {"name": "pallas-validate", "publish": True},
            "features": {"phase2": ["amaru-uplc"], "unstable": ["dep:blst"]},
            "dependencies": {"pallas-codec": {"workspace": True}, "blst": {"version": "0.3", "optional": True}},
            # dev-dependencies change should be ignored
            "dev-dependencies": {"hex": "0.4.3", "proptest": "1.7"},
        }
        crate_findings = sa._diff_crate_manifest("pallas-validate/Cargo.toml", old_crate, new_crate, "1.5.1", "1.5.1")
        crate_kinds = {f.kind for f in crate_findings}
        self.assertEqual(crate_kinds, {"feature-added", "dependencies-added"})


class TestWireAndPrBodyValidation(unittest.TestCase):
    def test_wire_path_matching(self) -> None:
        self.assertEqual(sa.match_wire_category("pallas-primitives/src/conway/model.rs"), "primitives-wire")
        self.assertEqual(
            sa.match_wire_category("pallas-primitives/src/dijkstra/model.rs"),
            "primitives-wire (unstable/dijkstra)",
        )
        self.assertEqual(
            sa.match_wire_category("pallas-network2/src/protocol/leiosfetch.rs"),
            "miniprotocol-wire (network2/experimental)",
        )
        self.assertEqual(
            sa.match_wire_category("pallas-network/src/miniprotocols/chainsync/codec.rs"),
            "miniprotocol-wire (network)",
        )
        self.assertIsNone(sa.match_wire_category("pallas-primitives/src/dijkstra/tests.rs"))
        self.assertIsNone(sa.match_wire_category("pallas-primitives/tests/stable_codec.rs"))
        self.assertIsNone(sa.match_wire_category("pallas-validate/src/phase1/conway.rs"))

    def test_cfg_test_line_ranges_excludes_inline_unit_tests(self) -> None:
        src = (
            "pub struct Foo { pub x: u64 }\n"
            "\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    #[test]\n"
            "    fn it_works() {\n"
            "        assert_eq!(1, 1);\n"
            "    }\n"
            "}\n"
        )
        ranges = sa._cfg_test_line_ranges(src)
        self.assertEqual(ranges, [(3, 9)])
        self.assertFalse(sa._line_in_ranges(1, ranges))
        self.assertTrue(sa._line_in_ranges(6, ranges))

    def test_pr_body_validation_cases(self) -> None:
        # No surface change -> always passes
        res = sa.validate_pr_body("", surface_changed=False)
        self.assertTrue(res.passed)
        self.assertEqual(res.status, "not-required")

        # Missing section
        res = sa.validate_pr_body("## Summary\nFix a bug.", surface_changed=True)
        self.assertFalse(res.passed)
        self.assertEqual(res.status, "missing-section")

        # Untouched template with comments, checkboxes, and blockquote prompts
        template_untouched = """
## Summary
Added Dijkstra sub-tx decoding.

## Public Surface Impact

- [ ] No public surface changes (internal / tests / docs / examples only)
- [x] Feature-gated / `unstable` Rust API

<!-- Briefly explain what public surface changed and why it is minimal and necessary. -->
> What changed and why is it minimal and necessary?

## Testing
cargo test
"""
        res = sa.validate_pr_body(template_untouched, surface_changed=True)
        self.assertFalse(res.passed)
        self.assertEqual(res.status, "missing-explanation")

        # Placeholder "None" when surface DID change
        res = sa.validate_pr_body("## Public Surface Impact\n\nNone.\n", surface_changed=True)
        self.assertFalse(res.passed)
        self.assertEqual(res.status, "missing-explanation")

        # Contradictory "No public surface changes" checkbox when surface DID change (even with prose!)
        contradictory_body = """
## Public Surface Impact

- [x] No public surface changes (internal / tests / docs / examples only)

Adds a helper method on `MultiEraTx` for downstream callers, keeping the change minimal.
"""
        res = sa.validate_pr_body(contradictory_body, surface_changed=True)
        self.assertFalse(res.passed)
        self.assertEqual(res.status, "contradictory-checkbox")
        # Same checkbox passes when no surface changed
        res_ok = sa.validate_pr_body(contradictory_body, surface_changed=False)
        self.assertTrue(res_ok.passed)

        # Real justification
        valid_body = """
## Summary
Decode Dijkstra sub-txs.

## Public Surface Impact

- [x] Feature-gated / `unstable` Rust API

Adds `dijkstra::SubTx` behind the `unstable` feature so downstream Leios nodes can decode sub-transactions without changing any default-feature v1 types.
"""
        res = sa.validate_pr_body(valid_body, surface_changed=True)
        self.assertTrue(res.passed)
        self.assertEqual(res.status, "ok")


class TestTruncationAndLabels(unittest.TestCase):
    def test_markdown_truncation_closes_blocks_under_limit(self) -> None:
        body = (
            "<!-- pallas-surface-audit -->\n"
            "## Public Surface Audit\n\n"
            "<details><summary>big</summary>\n\n"
            "```rust\n"
            + "\n".join(f"+ pub fn crate::item_{i}()" for i in range(4000))
            + "\n```\n</details>\n"
        )
        self.assertGreater(len(body), sa.GITHUB_COMMENT_LIMIT)
        truncated = sa.truncate_markdown(body, max_chars=sa.SAFE_COMMENT_LIMIT, base_ref="upstream/main")
        self.assertLessEqual(len(truncated), sa.GITHUB_COMMENT_LIMIT)
        self.assertEqual(truncated.count("```") % 2, 0)
        self.assertEqual(truncated.count("<details>"), truncated.count("</details>"))
        self.assertIn("$GITHUB_STEP_SUMMARY", truncated)
        self.assertIn("./scripts/surface-audit --base upstream/main", truncated)

    def test_recommended_labels(self) -> None:
        empty_report = sa.AuditReport(
            base_ref="main",
            head_ref="HEAD",
            merge_base="aaaaaaa",
            head_sha="bbbbbbb",
            working_tree=False,
            rustdoc_enabled=True,
            toolchain="nightly",
            touched_files=[],
            audited_crates=[],
            stable_default_api={},
            stable_feature_api={},
            experimental_default_api={},
            experimental_feature_api={},
            semver_findings=[],
            wire_findings=[],
            cargo_findings=[],
        )
        self.assertEqual(empty_report.recommended_labels(), ["surface:internal-only"])

        empty_report.stable_default_api["pallas-math"] = sa.ApiDiff(removed=["pub fn pallas_math::x()"])
        empty_report.stable_feature_api["pallas-primitives"] = sa.ApiDiff(added=["pub struct pallas_primitives::dijkstra::X"])
        empty_report.experimental_default_api["pallas-network2"] = sa.ApiDiff(added=["pub struct pallas_network2::Y"])
        empty_report.wire_findings.append(sa.WireFinding("pallas-codec/src/utils.rs", "cbor-flat-codec", ["cbor-codec-or-tags"], 5, 1))
        empty_report.cargo_findings.append(sa.CargoFinding("pallas/Cargo.toml", "feature-added", "`foo`"))
        self.assertEqual(
            empty_report.recommended_labels(),
            [
                "surface:breaking",
                "surface:default-api",
                "surface:unstable-api",
                "surface:experimental-api",
                "surface:wire",
                "surface:cargo",
            ],
        )


class TestGitIntegrationAndExitCodes(unittest.TestCase):
    def _git(self, repo: Path, *args: str) -> str:
        env = os.environ.copy()
        env.update(
            {
                "GIT_AUTHOR_NAME": "Test",
                "GIT_AUTHOR_EMAIL": "test@example.com",
                "GIT_COMMITTER_NAME": "Test",
                "GIT_COMMITTER_EMAIL": "test@example.com",
            }
        )
        proc = subprocess.run(
            ["git", *args],
            cwd=str(repo),
            env=env,
            text=True,
            capture_output=True,
            check=True,
        )
        return proc.stdout.strip()

    def test_merge_base_no_renames_comment_filtering_and_exit_codes(self) -> None:
        with tempfile.TemporaryDirectory(prefix="surface-audit-git-test-") as tmp:
            repo = Path(tmp)
            self._git(repo, "init", "-b", "main")
            (repo / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["pallas-primitives"]\n'
                '[workspace.package]\nversion = "1.5.1"\nrust-version = "1.88"\n',
                encoding="utf-8",
            )
            prim_src = repo / "pallas-primitives" / "src" / "conway"
            prim_src.mkdir(parents=True)
            (repo / "pallas-primitives" / "Cargo.toml").write_text(
                '[package]\nname = "pallas-primitives"\nversion.workspace = true\n'
                '[features]\nunstable = []\n',
                encoding="utf-8",
            )
            (repo / "pallas-primitives" / "src" / "lib.rs").write_text("pub mod conway;\n", encoding="utf-8")
            (prim_src / "model.rs").write_text("pub struct Tx { pub x: u64 }\n", encoding="utf-8")
            self._git(repo, "add", ".")
            self._git(repo, "commit", "-m", "initial")

            # Create feature branch from initial commit.
            self._git(repo, "checkout", "-b", "feat/wire-touch")

            # Advance `main` with an unrelated Cargo MSRV bump (must NOT pollute our PR diff!).
            self._git(repo, "checkout", "main")
            (repo / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["pallas-primitives"]\n'
                '[workspace.package]\nversion = "1.5.1"\nrust-version = "1.97"\n',
                encoding="utf-8",
            )
            self._git(repo, "commit", "-am", "advance main msrv")

            # Back on feature branch: first make a comment-only edit in model.rs -> should NOT flag wire!
            self._git(repo, "checkout", "feat/wire-touch")
            (prim_src / "model.rs").write_text("// doc comment only\npub struct Tx { pub x: u64 }\n", encoding="utf-8")
            self._git(repo, "commit", "-am", "docs only")

            report_docs = sa.run_audit(
                repo_root=repo,
                base_ref="main",
                head_ref="HEAD",
                working_tree=False,
                no_rustdoc=True,
                direct_only=False,
                toolchain=None,
                semver_mode="never",
                experimental_crates=sa.DEFAULT_EXPERIMENTAL_CRATES,
                pr_body="",
                target_dir=None,
            )
            # Crucially: main's rust-version bump is NOT in merge-base..HEAD, and comment-only edit is NOT wire!
            self.assertEqual(report_docs.cargo_findings, [])
            self.assertEqual(report_docs.wire_findings, [])
            self.assertFalse(report_docs.has_any_surface_change)

            # Now make a real CBOR tag change in model.rs.
            (prim_src / "model.rs").write_text(
                "// doc comment only\n#[cbor(map)]\npub struct Tx { #[n(0)] pub x: u64 }\n",
                encoding="utf-8",
            )
            self._git(repo, "commit", "-am", "add cbor attr")

            pr_body_file = repo / "pr_body.md"
            pr_body_file.write_text("## Summary\nNo surface section yet.\n", encoding="utf-8")
            json_out = repo / "report.json"

            # Advisory mode (default) -> exit 0 even when PR justification is missing.
            old_cwd = Path.cwd()
            try:
                os.chdir(repo)
                rc_advisory = sa.main(
                    [
                        "--base",
                        "main",
                        "--no-rustdoc",
                        "--pr-body-file",
                        str(pr_body_file),
                        "--json-out",
                        str(json_out),
                        "--quiet",
                    ]
                )
                self.assertEqual(rc_advisory, sa.EXIT_OK)
                data = json.loads(json_out.read_text(encoding="utf-8"))
                self.assertTrue(data["summary"]["wire_changed"])
                self.assertFalse(data["summary"]["cargo_changed"])
                self.assertEqual(data["pr_body_check"]["status"], "missing-section")

                # Strict mode -> exit 1.
                rc_strict = sa.main(
                    [
                        "--base",
                        "main",
                        "--no-rustdoc",
                        "--pr-body-file",
                        str(pr_body_file),
                        "--strict",
                        "--quiet",
                    ]
                )
                self.assertEqual(rc_strict, sa.EXIT_POLICY_FAILURE)

                # Tool error (invalid base ref) -> exit 2.
                rc_err = sa.main(["--base", "refs/heads/does-not-exist", "--no-rustdoc", "--quiet"])
                self.assertEqual(rc_err, sa.EXIT_TOOL_ERROR)
            finally:
                os.chdir(old_cwd)


if __name__ == "__main__":
    unittest.main()
