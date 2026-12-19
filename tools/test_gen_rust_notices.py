#!/usr/bin/env python3
"""Tests of the licence-file picking in gen-rust-notices.py (run: python3 tools/test_gen_rust_notices.py)."""
import importlib.util
import os
import tempfile
import unittest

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


if __name__ == "__main__":
    unittest.main()
