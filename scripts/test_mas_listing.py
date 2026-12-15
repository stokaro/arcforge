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
                self.assertEqual(listing["localizations"]["en-US"]["name"], name)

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

    @staticmethod
    def read_listing(filename):
        return json.loads((LISTINGS / filename).read_text(encoding="utf-8"))
