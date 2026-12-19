#!/usr/bin/env python3
"""Tests of gen-theme.py: the build must fail on an unknown section, a bad key or a value of the wrong type.
Run: python3 macos/tools/test_gen_theme.py   (also run by `build.sh --check`)"""
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("gen_theme", Path(__file__).with_name("gen-theme.py"))
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)

VALID = {
    "colors": {"text": [1.0, 1.0, 1.0, 0.98]},
    "stops_white": {"rim": [0.61, 0.26, 0.11, 0.3], "glass_light": [0.16, 0.045, 0.0, 0.055]},
    "stops_black": {"top_shade": [0.77, 0.64, 0.3, 0.0]},
    "sizes": {"bar_max_w": 960.0, "shadow_pad": 16.0},
    "sizes_u32": {"audio_client_w": 440},
    "window_ints": {"min_client_w": 480},
    "durations_ms": {"settings_fade": 260, "hide_after": 2000},
}


class GeneratorTests(unittest.TestCase):
    def fails(self, table, fragment):
        with self.assertRaises(gen.Error) as context:
            gen.render(table)
        self.assertIn(fragment, str(context.exception))

    def test_valid_input_gives_one_constant_per_key(self):
        out = gen.render(VALID)
        self.assertIn("static let text = NSColor(srgbRed: 1.0, green: 1.0, blue: 1.0, alpha: 0.98)", out)
        self.assertIn("static let barMaxW: CGFloat = 960.0", out)
        self.assertIn("static let audioClientW: CGFloat = 440", out)
        self.assertIn("static let minClientW: Int = 480", out)
        self.assertIn("static let settingsFade: TimeInterval = 0.260", out)
        self.assertIn("static let hideAfter: TimeInterval = 2.000", out)

    def test_renamed_keys_use_their_mac_names(self):
        out = gen.render(VALID)
        self.assertIn("static let glassWash: [CGFloat] = [0.16, 0.045, 0.0, 0.055]", out)
        self.assertIn("static let glassRim: [CGFloat] = [0.61, 0.26, 0.11, 0.3]", out)
        self.assertIn("static let rim: [NSColor] = [NSColor(srgbRed: 1.0, green: 1.0, blue: 1.0, alpha: 0.61)", out)
        self.assertIn("static let topShade: [CGFloat] = [0.77, 0.64, 0.3, 0.0]", out)
        self.assertIn("static let glassShadowReach: CGFloat = 16.0", out)

    def test_unknown_section_fails(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "theme.toml")
            path.write_text("[colours]\ntext = [1.0, 1.0, 1.0, 1.0]\n", encoding="utf-8")
            with self.assertRaises(gen.Error) as context:
                gen.load(path)
        self.assertIn("unknown section", str(context.exception))

    def test_bad_key_fails(self):
        self.fails({"sizes": {"BarMaxW": 960.0}}, "snake_case")

    def test_integer_where_float_expected_fails(self):
        self.fails({"sizes": {"bar_h": 60}}, "expected a float")

    def test_float_where_integer_expected_fails(self):
        self.fails({"durations_ms": {"hide_after": 2000.0}}, "expected a whole number")

    def test_colour_with_three_values_fails(self):
        self.fails({"colors": {"text": [1.0, 1.0, 1.0]}}, "expected 4 floats")


if __name__ == "__main__":
    unittest.main()
