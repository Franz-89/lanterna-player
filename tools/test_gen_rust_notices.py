#!/usr/bin/env python3
"""Tests of the licence-file picking in gen-rust-notices.py (run: python3 tools/test_gen_rust_notices.py)."""
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("gen", os.path.join(os.path.dirname(__file__), "gen-rust-notices.py"))
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)


class LicenceFiles(unittest.TestCase):
    def test_picks_licence_notice_and_licenses_folder(self):
        with tempfile.TemporaryDirectory() as d:
            for name in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "COPYING.txt", "README.md", "Cargo.toml"):
                open(os.path.join(d, name), "w").write("x")
            os.mkdir(os.path.join(d, "licenses"))
            open(os.path.join(d, "licenses", "Apache-2.0.txt"), "w").write("x")
            found = [n for n, _ in gen.licence_files({"manifest_path": os.path.join(d, "Cargo.toml")})]
            self.assertEqual(
                sorted(found),
                ["COPYING.txt", "LICENSE-APACHE", "LICENSE-MIT", "NOTICE", "licenses/Apache-2.0.txt"],
            )

    def test_crate_without_licence_files(self):
        with tempfile.TemporaryDirectory() as d:
            open(os.path.join(d, "Cargo.toml"), "w").write("x")
            self.assertEqual(gen.licence_files({"manifest_path": os.path.join(d, "Cargo.toml")}), [])


    def test_alignment_crate_source_header(self):
        with tempfile.TemporaryDirectory() as d:
            source = Path(d) / "src"
            source.mkdir()
            (source / "lib.rs").write_text(
                "// Copyright (C) kaegi\n//\n// GPL terms\n\nfn do_work() {}",
                encoding="utf-8",
            )
            header, = gen.notice_texts({"name": "alass-core", "manifest_path": os.path.join(d, "Cargo.toml")})
            self.assertIn("Copyright (C) kaegi\n\nGPL terms", header)
            self.assertNotIn("do_work", header)

    def test_meshopt_notices_include_the_bundled_meshoptimizer_licence(self):
        with tempfile.TemporaryDirectory() as d:
            source = Path(d) / "vendor" / "src"
            source.mkdir(parents=True)
            (source / "meshoptimizer.h").write_text(
                "int f();\n\n/**\n * Copyright (c) 2016-2026 Arseny Kapoulkine\n *\n"
                " * Permission is hereby granted.\n */\n",
                encoding="utf-8",
            )
            pkg = {"name": "meshopt", "manifest_path": str(Path(d) / "Cargo.toml"), "authors": ["A. Author"]}
            text, = gen.notice_texts(pkg)
            self.assertIn("Copyright (c) A. Author", text)
            self.assertIn("Copyright (c) 2016-2026 Arseny Kapoulkine\n\nPermission is hereby granted.", text)
            self.assertNotIn("int f", text)

    def test_ufbx_notice_carries_the_mit_terms_and_the_authors(self):
        with tempfile.TemporaryDirectory() as d:
            pkg = {"name": "ufbx", "manifest_path": str(Path(d) / "Cargo.toml"), "authors": ["B. Author <b@example.com>"]}
            text, = gen.notice_texts(pkg)
        self.assertIn("Copyright (c) B. Author", text)
        self.assertIn("Permission is hereby granted", text)

    def test_vad_notices_include_the_bundled_c_library(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "LICENSE").write_text("MIT", encoding="utf-8")
            libfvad = root / "resources" / "libfvad"
            libfvad.mkdir(parents=True)
            for name in ("LICENSE", "PATENTS", "AUTHORS"):
                (libfvad / name).write_text(f"libfvad {name}", encoding="utf-8")
            self.assertEqual(
                list(gen.notice_texts({"name": "webrtc-vad", "manifest_path": str(root / "Cargo.toml")})),
                ["MIT", "libfvad LICENSE", "libfvad PATENTS", "libfvad AUTHORS"],
            )

    def test_crates_with_bundled_texts_outside_the_usual_names(self):
        for crate, folder, names in (
            ("libwebp-sys", "vendor", ("COPYING", "PATENTS")),
            ("rav1e", "", ("PATENTS",)),
        ):
            with self.subTest(crate), tempfile.TemporaryDirectory() as d:
                root = Path(d)
                (root / "LICENSE").write_text("own", encoding="utf-8")
                (root / folder).mkdir(exist_ok=True)
                for name in names:
                    (root / folder / name).write_text(f"{crate} {name}", encoding="utf-8")
                self.assertEqual(
                    list(gen.notice_texts({"name": crate, "manifest_path": str(root / "Cargo.toml")})),
                    ["own", *(f"{crate} {name}" for name in names)],
                )


if __name__ == "__main__":
    unittest.main()
