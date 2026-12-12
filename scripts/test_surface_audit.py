#!/usr/bin/env python3
"""Unit and git-integration tests for scripts/surface_audit."""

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
            sa.compute_affected_crates(touched, self.crates, self.crates),
            [],
        )

    def test_reverse_dependency_expansion(self) -> None:
        touched = ["pallas-primitives/src/conway/model.rs"]
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates),
            ["pallas-primitives", "pallas-traverse"],
        )
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates, direct_only=True),
            ["pallas-primitives"],
        )
        # Direct edit to umbrella `pallas` still audits `pallas`.
        self.assertEqual(
            sa.compute_affected_crates(["pallas/src/lib.rs"], self.crates, self.crates),
            ["pallas"],
        )

    def test_isolated_crate_does_not_expand(self) -> None:
        touched = ["pallas-math/src/lib.rs"]
        self.assertEqual(
            sa.compute_affected_crates(touched, self.crates, self.crates),
            ["pallas-math"],
        )

    def test_root_cargo_change_triggers_all_published_crates(self) -> None:
        self.assertEqual(
            sa.compute_affected_crates(["Cargo.toml"], self.crates, self.crates),
            ["pallas", "pallas-codec", "pallas-math", "pallas-primitives", "pallas-traverse"],
        )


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
        )
        self.assertEqual(empty_report.recommended_labels(), ["surface:internal-only"])

        empty_report.stable_default_api["pallas-math"] = sa.ApiDiff(removed=["pub fn pallas_math::x()"])
        empty_report.stable_feature_api["pallas-primitives"] = sa.ApiDiff(added=["pub struct pallas_primitives::dijkstra::X"])
        empty_report.experimental_default_api["pallas-network2"] = sa.ApiDiff(added=["pub struct pallas_network2::Y"])
        self.assertEqual(
            empty_report.recommended_labels(),
            [
                "surface:breaking",
                "surface:default-api",
                "surface:unstable-api",
                "surface:experimental-api",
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

    def test_merge_base_isolation_and_exit_codes(self) -> None:
        with tempfile.TemporaryDirectory(prefix="surface-audit-git-test-") as tmp:
            repo = Path(tmp)
            self._git(repo, "init", "-b", "main")
            (repo / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["pallas-primitives", "pallas-math"]\n'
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

            math_src = repo / "pallas-math" / "src"
            math_src.mkdir(parents=True)
            (repo / "pallas-math" / "Cargo.toml").write_text(
                '[package]\nname = "pallas-math"\nversion.workspace = true\n',
                encoding="utf-8",
            )
            (math_src / "lib.rs").write_text("pub fn add(a: u64, b: u64) -> u64 { a + b }\n", encoding="utf-8")
            self._git(repo, "add", ".")
            self._git(repo, "commit", "-m", "initial")

            # Create feature branch from initial commit.
            self._git(repo, "checkout", "-b", "feat/primitives-edit")

            # Advance `main` with an unrelated edit in pallas-math (must NOT pollute our PR diff!).
            self._git(repo, "checkout", "main")
            (math_src / "lib.rs").write_text("pub fn add(a: u64, b: u64) -> u64 { a + b }\npub fn sub(a: u64, b: u64) -> u64 { a - b }\n", encoding="utf-8")
            self._git(repo, "commit", "-am", "advance main pallas-math")

            # Back on feature branch: edit pallas-primitives.
            self._git(repo, "checkout", "feat/primitives-edit")
            (prim_src / "model.rs").write_text("pub struct Tx { pub x: u64, pub y: u64 }\n", encoding="utf-8")
            self._git(repo, "commit", "-am", "edit primitives")

            json_out = repo / "report.json"
            old_cwd = Path.cwd()
            try:
                os.chdir(repo)
                rc = sa.main(["--base", "main", "--no-rustdoc", "--json-out", str(json_out), "--quiet"])
                self.assertEqual(rc, sa.EXIT_OK)
                data = json.loads(json_out.read_text(encoding="utf-8"))
                # Crucially: main's pallas-math edit is NOT in merge-base..HEAD.
                self.assertEqual(data["audited_crates"], ["pallas-primitives"])
                self.assertEqual(data["summary"]["recommended_labels"], ["surface:internal-only"])

                # Tool error (invalid base ref) -> exit 2.
                rc_err = sa.main(["--base", "refs/heads/does-not-exist", "--no-rustdoc", "--quiet"])
                self.assertEqual(rc_err, sa.EXIT_TOOL_ERROR)
            finally:
                os.chdir(old_cwd)


if __name__ == "__main__":
    unittest.main()
