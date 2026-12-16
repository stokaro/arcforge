"""Check the public listing drafts without an App Store Connect account."""

import json
from pathlib import Path
import unittest


LISTINGS = Path(__file__).resolve().parents[1] / "appstore"
PRODUCTS = (
    ("listing.json", "com.stokaro.arcforge", "ArcForge"),
    ("free-listing.json", "com.stokaro.arcforge.unpacker", "ArcForge Unpacker Free"),
)


class ListingTests(unittest.TestCase):
    def test_product_identities(self):
        for filename, bundle_id, name in PRODUCTS:
            listing = self.read_listing(filename)
            with self.subTest(listing=filename):
                self.assertEqual(listing["bundle_id"], bundle_id)
                self.assertEqual(listing["seller"], "V-Media s.r.o.")
                self.assertEqual(listing["brand"], "Stokaro")
                self.assertEqual(listing["primary_locale"], "en-US")
                self.assertEqual(listing["platform"], "MAC_OS")
                self.assertEqual(listing["primary_category"], "UTILITIES")
                self.assertEqual(listing["bundle_category"], "public.app-category.utilities")
                self.assertIn(listing["primary_locale"], listing["localizations"])
                for locale, fields in listing["localizations"].items():
                    with self.subTest(locale=locale):
                        self.assertEqual(fields["name"], name)

    def test_localized_copy_fits_store_field_limits(self):
        for filename, _, _ in PRODUCTS:
            for locale, fields in self.read_listing(filename)["localizations"].items():
                for field, minimum, maximum in (
                    ("name", 2, 30),
                    ("subtitle", 0, 30),
                    ("description", 1, 4000),
                    ("promotional_text", 0, 170),
                    ("keywords", 1, 100),
                ):
                    with self.subTest(listing=filename, locale=locale, field=field):
                        value = fields[field]
                        if field in {"subtitle", "promotional_text"} and value is None:
                            continue
                        self.assertIsInstance(value, str)
                        size = len(value.encode("utf-8")) if field == "keywords" else len(value)
                        self.assertGreaterEqual(size, minimum)
                        self.assertLessEqual(size, maximum)

    def test_reviewer_notes_use_the_samples_from_the_matching_capture(self):
        draft = (LISTINGS / "review-notes.md").read_text(encoding="utf-8")
        paid = draft.split("## Notes to paste after verification\n", 1)[1]
        paid, checklist, _ = paid.partition("\n## Candidate checklist")
        self.assertTrue(checklist)
        free = self.read_listing("free-listing.json")["review_notes_draft_en"]
        for product, notes, samples in (
            ("ArcForge", paid.strip(), ("Design Assets.zip", "Guide.txt", "Overview.txt", "Palette.txt")),
            ("ArcForge Unpacker Free", free, ("Trip Photos.zip", "Captions.txt", "Field Notes.tar.gz", "Route.txt")),
        ):
            with self.subTest(product=product):
                self.assertLessEqual(len(notes.encode("utf-8")), 4000)
                for sample in samples:
                    self.assertIn(sample, notes)

    @staticmethod
    def read_listing(filename):
        return json.loads((LISTINGS / filename).read_text(encoding="utf-8"))
