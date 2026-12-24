#!/usr/bin/env python3
"""Tests of site_news.py (run: python3 tools/test_site_news.py)."""
import contextlib
import importlib.util
import io
import json
import os
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

spec = importlib.util.spec_from_file_location("news", os.path.join(os.path.dirname(__file__), "site_news.py"))
news = importlib.util.module_from_spec(spec)
sys.modules["news"] = news  # dataclasses looks the module up
spec.loader.exec_module(news)

NEWS_SHELL = '<main><!--news:list--><p>fallback</p><!--/news:list--></main>'
HOME_SHELL = '<p class="news-line"><!--news:line--><!--/news:line--></p>'

NOTES_OLD = """<!-- news: Two display fixes -->
Lanterna 0.8.1 is a small update.

**Install**
- **Windows:** download `Setup.exe`.

**Fixes**
- Videos open in a window with the right shape.
"""

NOTES_NEW = """<!-- news: Photos and 3D models -->
<!-- news-image: media/p.jpg | A lantern -->
Lanterna 1.0 opens photos and 3D models.

**Requirements:** Windows 10.

**What's new**
- **Photos:** open a picture.
  - **Formats:** JPEG and PNG.
    - **RAW:** many cameras.
  - **Zoom:** the wheel.
- **Editor:** crop it.

**Licences:** GPL, see [the licence](https://example.org/gpl) and [the page](compare.html).

**Note:** updates itself.
"""


def releases(*tags):
    return [{"tagName": t, "publishedAt": f"2026-12-{20 + i:02d}T10:00:00Z"} for i, t in enumerate(tags)]


class Workspace:
    def __init__(self, notes):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.notes, self.site, self.out = root / "notes", root / "site", root / "out"
        for d in (self.notes, self.site / "media", self.out):
            d.mkdir(parents=True)
        for tag, text in notes.items():
            (self.notes / f"{tag}.md").write_bytes(text.encode("utf-8"))
        (self.site / "media" / "p.jpg").write_bytes(b"jpg")
        (self.out / "news.html").write_text(NEWS_SHELL, encoding="utf-8")
        (self.out / "index.html").write_text(HOME_SHELL, encoding="utf-8")
        self.list = root / "releases.json"

    def build(self, rels):
        self.list.write_text(json.dumps(rels), encoding="utf-8")
        with contextlib.redirect_stderr(io.StringIO()) as err:
            code = news.main(["x", "build", str(self.notes), str(self.list), str(self.site), str(self.out)])
        return code, err.getvalue()

    def read(self, name):
        return (self.out / name).read_text(encoding="utf-8")

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.tmp.cleanup()


class Publication(unittest.TestCase):
    def test_an_unpublished_version_is_nowhere(self):
        with Workspace({"v0.8.1": NOTES_OLD, "v1.0.0": NOTES_NEW}) as w:
            code, _ = w.build(releases("v0.8.1"))
            self.assertEqual(code, 0)
            for name in ("news.html", "index.html", "news.xml"):
                text = w.read(name)
                self.assertNotIn("1.0.0", text, name)
                self.assertNotIn("New in 1.0", text, name)
                self.assertNotIn("3D models", text, name)
            self.assertIn("New in 0.8.1: two display fixes", w.read("index.html"))
            self.assertFalse((w.out / "media" / "p.jpg").exists())

    def test_drafts_prereleases_and_other_tags_do_not_count(self):
        rels = releases("v0.8.1") + [
            {"tagName": "v1.0.0", "publishedAt": "2026-12-22T00:00:00Z", "isPrerelease": True},
            {"tagName": "v1.0.1", "publishedAt": "2026-12-22T00:00:00Z", "isDraft": True},
            {"tagName": "libmpv-bin-3", "publishedAt": "2026-12-22T00:00:00Z"},
            {"tagName": "v1.0.2"},
        ]
        with Workspace({"v0.8.1": NOTES_OLD, "v1.0.0": NOTES_NEW}) as w:
            w.build(rels)
            self.assertNotIn("v1.0.0", w.read("news.html"))

    def test_newest_first_by_version_and_only_the_newest_is_open(self):
        with Workspace({"v0.8.1": NOTES_OLD, "v1.0.0": NOTES_NEW}) as w:
            code, _ = w.build(releases("v0.8.1", "v1.0.0"))
            page = w.read("news.html")
            self.assertEqual(code, 0)
            self.assertLess(page.index('id="v1.0.0"'), page.index('id="v0.8.1"'))
            self.assertIn('<details class="news-v" id="v1.0.0" open>', page)
            self.assertIn('<details class="news-v" id="v0.8.1">', page)
            self.assertIn("New in 1.0: photos and 3D models", w.read("index.html"))
            self.assertIn('datetime="2026-12-21"', page)
            self.assertIn("21 December 2026", page)
            self.assertNotIn("fallback", page)
            self.assertTrue((w.out / "media" / "p.jpg").is_file())

    def test_a_published_version_without_notes_is_skipped_with_a_warning(self):
        with Workspace({"v0.8.1": NOTES_OLD}) as w:
            code, err = w.build(releases("v0.8.1", "v0.2.0"))
            self.assertEqual(code, 0)
            self.assertIn("v0.2.0", err)
            self.assertNotIn('id="v0.2.0"', w.read("news.html"))

    def test_nothing_to_show_fails_instead_of_an_empty_page(self):
        with Workspace({"v0.8.1": NOTES_OLD}) as w:
            code, err = w.build(releases("v0.2.0"))
            self.assertEqual(code, 1)
            self.assertIn("empty news page", err)
            self.assertIn("fallback", w.read("news.html"))

    def test_a_list_that_is_not_json_fails(self):
        with Workspace({"v0.8.1": NOTES_OLD}) as w:
            w.list.write_text("", encoding="utf-8")
            with contextlib.redirect_stderr(io.StringIO()):
                code = news.main(["x", "build", str(w.notes), str(w.list), str(w.site), str(w.out)])
            self.assertEqual(code, 1)

    def test_a_shell_without_its_marked_region_fails(self):
        with Workspace({"v0.8.1": NOTES_OLD}) as w:
            (w.out / "index.html").write_text("<p></p>", encoding="utf-8")
            code, err = w.build(releases("v0.8.1"))
            self.assertEqual(code, 1)
            self.assertIn("news:line", err)

    def test_a_missing_picture_fails(self):
        with Workspace({"v1.0.0": NOTES_NEW}) as w:
            (w.site / "media" / "p.jpg").unlink()
            code, err = w.build(releases("v1.0.0"))
            self.assertEqual(code, 1)
            self.assertIn("media/p.jpg", err)


class Text(unittest.TestCase):
    def parse(self, text, version="1.0.0"):
        return news.parse_notes(version, text)

    def page(self, text):
        n = self.parse(text)
        return news.render_entry(news.Entry(n, "2026-12-20"), True)

    def test_install_requirements_and_note_are_left_out_and_the_rest_stays(self):
        page = self.page(NOTES_NEW)
        for gone in ("Requirements", "Windows 10", "updates itself", "Note"):
            self.assertNotIn(gone, page)
        self.assertIn("<h3>What's new</h3>", page)
        self.assertIn("<h3>Licences</h3>", page)
        self.assertIn("GPL", page)
        self.assertNotIn("Install", self.page(NOTES_OLD))
        self.assertNotIn("Setup.exe", self.page(NOTES_OLD))

    def test_nested_lists_are_nested(self):
        page = self.page(NOTES_NEW)
        self.assertIn("<li><strong>Photos:</strong> open a picture.\n<ul>\n<li><strong>Formats:</strong> JPEG and PNG.\n<ul>", page.replace("\n<ul>", "\n<ul>"))
        self.assertEqual(page.count("<ul>"), page.count("</ul>"))
        self.assertEqual(page.count("<li>"), page.count("</li>"))
        self.assertIn("<strong>RAW:</strong> many cameras.", page)
        self.assertLess(page.index("RAW"), page.index("Zoom"))
        self.assertLess(page.index("Zoom"), page.index("Editor"))

    def test_text_is_escaped_and_only_safe_links_become_links(self):
        text = (
            "<!-- news: x -->\nIntro <script>alert(1)</script> & more.\n\n**Fixes**\n"
            "- [bad](javascript:alert(1)) and [ok](https://example.org/a?b=1&c=2) and [home](compare.html) and `<b>code</b>`\n"
            "- [proto](//evil.example/x) <img src=x onerror=y>\n"
        )
        page = self.page(text)
        self.assertNotIn("<script", page)
        self.assertNotIn("<img", page)
        self.assertNotIn("javascript:", page)
        self.assertNotIn("evil.example", page)
        self.assertIn("&lt;script&gt;", page)
        self.assertIn('href="https://example.org/a?b=1&amp;c=2" rel="noopener"', page)
        self.assertIn('href="compare.html"', page)
        self.assertIn("<code>&lt;b&gt;code&lt;/b&gt;</code>", page)

    def test_a_headline_comes_from_the_comment_and_is_not_shown_as_text(self):
        n = self.parse(NOTES_NEW)
        self.assertEqual(n.headline, "Photos and 3D models")
        self.assertFalse(n.headline_from_text)
        self.assertNotIn("<!--", self.page(NOTES_NEW))
        self.assertEqual(n.image, ("media/p.jpg", "A lantern"))

    def test_a_missing_headline_is_the_first_sentence(self):
        n = self.parse("Lanterna 0.4.0 now casts to the **TV**. More text here.\n\n**What's new**\n- x\n")
        self.assertEqual(n.headline, "Lanterna 0.4.0 now casts to the TV")
        self.assertTrue(n.headline_from_text)
        long = self.parse("Word " * 40 + "end.\n")
        self.assertLessEqual(len(long.headline), news.HEADLINE_MAX)
        self.assertTrue(long.headline.endswith("…"))

    def test_windows_line_endings_read_the_same(self):
        self.assertEqual(self.page(NOTES_OLD), self.page(NOTES_OLD.replace("\n", "\r\n")))

    def test_the_home_line_keeps_proper_names(self):
        def line(version, headline):
            n = news.Notes(version, headline, None)
            return news.home_line(news.Entry(n, "2026-12-20"))
        self.assertEqual(line("1.0.0", "Photos and 3D models"), "New in 1.0: photos and 3D models")
        self.assertEqual(line("0.8.0", "Mac and Linux apps"), "New in 0.8: Mac and Linux apps")
        self.assertEqual(line("0.8.1", "Two fixes"), "New in 0.8.1: two fixes")
        self.assertEqual(line("0.5.0", "A tidier menu"), "New in 0.5: a tidier menu")


class Feed(unittest.TestCase):
    def test_the_feed_is_well_formed_and_carries_the_same_texts(self):
        with Workspace({"v0.8.1": NOTES_OLD, "v1.0.0": NOTES_NEW}) as w:
            w.build(releases("v0.8.1", "v1.0.0"))
            root = ET.fromstring(w.read("news.xml").encode("utf-8"))
            ns = {"a": "http://www.w3.org/2005/Atom"}
            entries = root.findall("a:entry", ns)
            self.assertEqual([e.find("a:id", ns).text for e in entries],
                             ["https://lanternaplayer.com/news.html#v1.0.0", "https://lanternaplayer.com/news.html#v0.8.1"])
            self.assertEqual(root.find("a:updated", ns).text, "2026-12-21T00:00:00Z")
            content = entries[0].find("a:content", ns).text
            self.assertIn("<strong>Photos:</strong>", content)
            self.assertIn('href="https://lanternaplayer.com/compare.html"', content)
            self.assertNotIn("Requirements", content)


class Check(unittest.TestCase):
    def run_check(self, notes, site=True):
        with Workspace(notes) as w:
            with contextlib.redirect_stderr(io.StringIO()) as err, contextlib.redirect_stdout(io.StringIO()):
                code = news.main(["x", "check", str(w.notes)] + ([str(w.site)] if site else []))
            return code, err.getvalue()

    def test_real_looking_notes_pass(self):
        self.assertEqual(self.run_check({"v0.8.1": NOTES_OLD, "v1.0.0": NOTES_NEW})[0], 0)

    def test_empty_unreadable_or_overlong_notes_fail(self):
        self.assertEqual(self.run_check({"v0.8.1": "  \n"})[0], 1)
        self.assertEqual(self.run_check({"v0.8.1": "x"})[0], 0)
        code, err = self.run_check({"v0.8.1": "<!-- news: " + "long " * 30 + "-->\nText.\n"})
        self.assertEqual(code, 1)
        self.assertIn("headline", err)
        with Workspace({"v0.8.1": NOTES_OLD}) as w:
            (w.notes / "v0.9.0.md").write_bytes(b"\xff\xfe\x00bad")
            with contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(news.main(["x", "check", str(w.notes)]), 1)

    def test_a_picture_that_is_not_there_fails(self):
        notes = NOTES_NEW.replace("media/p.jpg", "media/none.jpg")
        self.assertEqual(self.run_check({"v1.0.0": notes})[0], 1)
        self.assertEqual(self.run_check({"v1.0.0": notes}, site=False)[0], 0)

    def test_no_notes_files_fail(self):
        self.assertEqual(self.run_check({})[0], 1)


if __name__ == "__main__":
    unittest.main()
