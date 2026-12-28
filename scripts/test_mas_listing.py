"""Check the public listing drafts without an App Store Connect account."""

import json
from pathlib import Path
import re
import unittest


LISTINGS = Path(__file__).resolve().parents[1] / "appstore"
PRODUCTS = (
    ("listing.json", "com.stokaro.arcforge", "ArcForge"),
    ("free-listing.json", "com.stokaro.arcforge.unpacker", "ArcForge Unpacker"),
)


class ListingTests(unittest.TestCase):
    def test_product_identities(self):
        for filename, bundle_id, name in PRODUCTS:
            listing = self.read_listing(filename)
            with self.subTest(listing=filename):
                self.assertEqual(listing["bundle_id"], bundle_id)
                self.assertEqual(listing["bundle_name"], name)
                self.assertEqual(listing["seller"], "V-Media s.r.o.")
                self.assertEqual(listing["brand"], "Stokaro")
                self.assertEqual(listing["primary_locale"], "en-US")
                self.assertEqual(listing["platform"], "MAC_OS")
                self.assertEqual(listing["primary_category"], "UTILITIES")
                self.assertEqual(listing["bundle_category"], "public.app-category.utilities")
                self.assertIn(listing["primary_locale"], listing["localizations"])
                for locale, fields in listing["localizations"].items():
                    with self.subTest(locale=locale):
                        store_name = "ArcForge: Archive Manager" if (filename, locale) == ("listing.json", "en-US") else name
                        self.assertEqual(fields["name"], store_name)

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

    def test_the_apps_open_the_privacy_policy_of_their_listing(self):
        source = (LISTINGS.parent / "crates/ui-egui/src/help.rs").read_text(encoding="utf-8")
        address = re.search(r'const PRIVACY_POLICY: &str =\s*"([^"]+)"', source).group(1)
        for filename, _, _ in PRODUCTS:
            listing = self.read_listing(filename)
            with self.subTest(listing=filename):
                self.assertEqual(address, listing["privacy_policy_url"])
                base = "https://github.com/stokaro/arcforge/blob/main/appstore/"
                for key, document in (("privacy_policy_url", "privacy-policy.md"), ("support_url", "support.md")):
                    self.assertEqual(listing[key], base + document)
                    self.assertIn("ask@stokaro.com", (LISTINGS / document).read_text(encoding="utf-8"))

    def test_listing_minimum_and_review_instructions_match_the_products(self):
        arcforge = self.read_listing("listing.json")
        unpacker = self.read_listing("free-listing.json")
        self.assertEqual(arcforge["minimum_macos_version"], "12.0")
        self.assertEqual(unpacker["minimum_macos_version"], "11.0")
        self.assertIn("Mac App Store", unpacker["review_notes_draft_en"])
        self.assertNotIn("opens documentation", unpacker["review_notes_draft_en"])

    def test_the_unpacker_leads_to_the_number_of_arcforge(self):
        source = (LISTINGS.parent / "crates/ui-egui/src/arcforge_page.rs").read_text(encoding="utf-8")
        listing = self.read_listing("listing.json")
        self.assertNotIn("apple_id", listing)
        number = listing["app_store_apple_id"]
        self.assertRegex(number, r"^[1-9][0-9]+$")
        address = f"macappstore://apps.apple.com/app/id{number}"
        placement = self.read_listing("free-listing.json")["first_party_promotion"]
        self.assertEqual(placement["destination_url"], address)
        self.assertIn(f'const ADDRESS: &str = "{address}";', source)

    def test_reviewer_notes_use_the_samples_from_the_matching_capture(self):
        draft = (LISTINGS / "review-notes.md").read_text(encoding="utf-8")
        paid = draft.split("## Notes to paste after verification\n", 1)[1]
        paid, checklist, _ = paid.partition("\n## Candidate checklist")
        self.assertTrue(checklist)
        free = self.read_listing("free-listing.json")["review_notes_draft_en"]
        for product, notes, samples in (
            ("ArcForge", paid.strip(), ("Design Assets.zip", "Guide.txt", "Overview.txt", "Palette.txt")),
            ("ArcForge Unpacker", free, ("Trip Photos.zip", "Captions.txt", "Field Notes.tar.gz", "Route.txt")),
        ):
            with self.subTest(product=product):
                self.assertLessEqual(len(notes.encode("utf-8")), 4000)
                for sample in samples:
                    self.assertIn(sample, notes)

    @staticmethod
    def read_listing(filename):
        return json.loads((LISTINGS / filename).read_text(encoding="utf-8"))
