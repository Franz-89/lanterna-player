#!/usr/bin/env python3
"""Tests of gen-strings.py: the build must fail on a missing key, a placeholder mismatch and a bad override.
Run: python3 macos/tools/test_gen_strings.py   (also run by `build.sh --check`)"""
import importlib.util
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("gen_strings", Path(__file__).with_name("gen-strings.py"))
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)

SHARED = {
    "it": 'greeting = "Ciao {name}"\nbye = "Arrivederci"\n',
    "en": 'greeting = "Hello {name}"\nbye = "Goodbye"\n',
}
MAC = {
    "it": 'mac_quit = "Esci"\nbye = "A presto"\n',
    "en": 'mac_quit = "Quit"\nbye = "See you"\n',
}


def run(shared, mac):
    with tempfile.TemporaryDirectory() as tmp:
        shared_dir, mac_dir = Path(tmp, "shared"), Path(tmp, "mac")
        for directory, files in ((shared_dir, shared), (mac_dir, mac)):
            directory.mkdir()
            for code, text in files.items():
                (directory / f"{code}.toml").write_text(text, encoding="utf-8")
        return gen.render(gen.merge(gen.load_dir(shared_dir), gen.load_dir(mac_dir), shared_dir, mac_dir))


class GeneratorTests(unittest.TestCase):
    def fails(self, shared, mac, fragment):
        with self.assertRaises(gen.Error) as context:
            run(shared, mac)
        self.assertIn(fragment, str(context.exception))

    def test_valid_input_gives_tables_with_mac_overrides(self):
        out = run(SHARED, MAC)
        self.assertIn("case macQuit", out)
        self.assertIn('"Hello {name}"', out)
        self.assertIn('"See you"', out)
        self.assertNotIn('"Goodbye"', out)

    def test_missing_key_fails(self):
        plain = {"it": 'mac_quit = "Esci"\n', "en": 'mac_quit = "Quit"\n'}
        self.fails({**SHARED, "en": 'greeting = "Hello {name}"\n'}, plain, "missing: ['bye']")

    def test_missing_mac_key_fails(self):
        self.fails(SHARED, {**MAC, "en": 'bye = "See you"\n'}, "missing: ['mac_quit']")

    def test_wrong_placeholder_fails(self):
        self.fails({**SHARED, "en": 'greeting = "Hello {nome}"\nbye = "Goodbye"\n'}, MAC, "placeholders")

    def test_override_of_nothing_fails(self):
        both = {code: text + 'typo = "x"\n' for code, text in MAC.items()}
        self.fails(SHARED, both, "overrides nothing")

    def test_mac_key_shadowing_shared_fails(self):
        both = {code: text + 'mac_bye = "x"\n' for code, text in MAC.items()}
        shared = {code: text + 'mac_bye = "y"\n' for code, text in SHARED.items()}
        self.fails(shared, both, "also exists in the shared file")

    def test_language_missing_on_one_side_fails(self):
        self.fails(SHARED, {"it": MAC["it"]}, "language files differ")

    def test_unclosed_placeholder_fails(self):
        self.fails({**SHARED, "en": 'greeting = "Hello {name"\nbye = "Goodbye"\n'}, MAC, "unclosed")


if __name__ == "__main__":
    unittest.main()
