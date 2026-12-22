#!/usr/bin/env python3
"""Tests of check_media_kinds.py (run: python3 tools/test_check_media_kinds.py)."""
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("guard", os.path.join(os.path.dirname(__file__), "check_media_kinds.py"))
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


def violations(files):
    with tempfile.TemporaryDirectory() as d:
        for rel, text in files.items():
            path = Path(d, rel)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return [(rel, line) for rel, line, _ in guard.scan(Path(d))]


class RustRules(unittest.TestCase):
    def test_a_variant_in_app_code_is_flagged(self):
        found = violations({"windows/src/a.rs": "fn f(k: MediaKind) -> bool {\n    k == MediaKind::Audio\n}\n"})
        self.assertEqual(found, [("windows/src/a.rs", 2)])

    def test_a_grouped_import_of_variants_is_flagged(self):
        self.assertEqual(len(violations({"linux/src/a.rs": "use lanterna_core::MediaKind::{Audio, Image};\n"})), 1)

    def test_comments_the_const_all_and_the_type_alone_are_not_flagged(self):
        text = "/// See [`MediaKind::Image`].\n// MediaKind::Audio\nfn f(k: MediaKind) { for x in MediaKind::ALL {} }\n"
        self.assertEqual(violations({"windows/src/a.rs": text}), [])

    def test_tests_are_exempt(self):
        text = "fn t() { MediaKind::Audio }\n"
        files = {
            "core/src/x/tests.rs": text,
            "core/src/x/a_tests.rs": text,
            "windows/src/tests/b.rs": text,
            "core/src/y.rs": "fn real() {}\n#[cfg(test)]\nmod tests {\n    fn t() { MediaKind::Audio }\n}\n",
            "core/src/z.rs": "#[cfg(test)]\nuse x::MediaKind::Audio;\nfn real() {}\n",
        }
        self.assertEqual(violations(files), [])

    def test_code_after_a_test_module_is_still_scanned(self):
        text = "#[cfg(test)]\nmod tests {\n    fn t() { MediaKind::Audio }\n}\nfn f() { MediaKind::Image }\n"
        self.assertEqual(violations({"core/src/a.rs": text}), [("core/src/a.rs", 5)])

    def test_the_allowlist_and_the_cast_server_kind_are_exempt(self):
        text = "fn f() { MediaKind::Audio }\n"
        files = {
            "core/src/media/formats.rs": text,
            "core/src/media/profile.rs": text,
            "core/src/engine/player/media_info.rs": text,
            "core/src/cast/http/server.rs": text,
        }
        self.assertEqual(violations(files), [])


class SwiftRules(unittest.TestCase):
    def test_comparisons_with_a_media_kind_are_flagged(self):
        text = "let a = info.kind == .audio\nlet b = kind != .image\nlet c = MediaKind.video\n"
        found = violations({"macos/Sources/A.swift": text})
        self.assertEqual([line for _, line in found], [1, 2, 3])

    def test_track_kinds_are_not_media_kinds(self):
        text = "let a = tracks.filter { $0.kind == .audio }\nlet b = track.kind == .subtitle\n"
        self.assertEqual(violations({"macos/Sources/A.swift": text}), [])

    def test_a_switch_on_a_kind_flags_its_cases_only(self):
        text = "switch info.kind {\ncase .audio: x()\ndefault: break\n}\nswitch mode {\ncase .audio: y()\n}\n"
        self.assertEqual([line for _, line in violations({"macos/Sources/A.swift": text})], [2])

    def test_swift_tests_are_not_scanned(self):
        self.assertEqual(violations({"macos/Tests/A.swift": "let a = kind == .audio\n"}), [])


class Counting(unittest.TestCase):
    def test_a_clean_tree_passes_and_count_never_fails(self):
        with tempfile.TemporaryDirectory() as d:
            Path(d, "windows/src").mkdir(parents=True)
            Path(d, "windows/src/a.rs").write_text("fn f() { MediaKind::Audio }\n")
            self.assertEqual(guard.main(["--root", d]), 1)
            self.assertEqual(guard.main(["--root", d, "--count"]), 0)
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(guard.main(["--root", d]), 0)


if __name__ == "__main__":
    unittest.main()
