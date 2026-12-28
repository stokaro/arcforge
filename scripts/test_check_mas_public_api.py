from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True

import check_mas_public_api as check  # noqa: E402


PUBLIC = {
    "CGColorSpaceCreateDeviceRGB", "NSCursor", "NSApplication", "open", "title", "isOpaque", "performKeyEquivalent",
    "frameResizeCursorFromPosition", "inDirections", "zoomInCursor", "bzero", "NSURLSession",
}


def imported(*symbols):
    return "".join(f"                 (undefined) external _{name} (from {library})\n" for name, library in symbols)


class PublicApiTests(unittest.TestCase):
    def test_public_functions_classes_and_symbol_variants_pass(self):
        listing = imported(
            ("CGColorSpaceCreateDeviceRGB", "CoreGraphics"), ("OBJC_CLASS_$_NSCursor", "AppKit"),
            ("open$NOCANCEL", "libSystem"), ("objc_retain", "libobjc"), ("NSExtensionMain", "Foundation"),
        )
        self.assertEqual(check.private_imports(listing, PUBLIC), [])

    def test_intel_stack_probes_are_a_compiler_contract_with_libsystem(self):
        # nm -m prints four underscores, including the Mach-O prefix.
        listing = imported(("___chkstk_darwin", "libSystem"), ("___chkstk_darwin", "AppKit"))
        self.assertEqual(check.private_imports(listing, PUBLIC), ["___chkstk_darwin from AppKit"])

    def test_the_private_functions_that_the_first_packages_imported_are_found(self):
        listing = imported(
            ("CGSMainConnectionID", "CoreGraphics"), ("CGSSetWindowBackgroundBlurRadius", "CoreGraphics"),
            ("CGColorSpaceCreateDeviceRGB", "CoreGraphics"),
        )
        self.assertEqual(check.private_imports(listing, PUBLIC), [
            "CGSMainConnectionID from CoreGraphics", "CGSSetWindowBackgroundBlurRadius from CoreGraphics",
        ])

    def test_private_methods_and_classes_are_found_among_the_strings(self):
        strings = [
            "_wantsKeyDownForEvent:", "busyButClickableCursor", "NSTitlebarContainerThing",
            "performKeyEquivalent:", "frameResizeCursorFromPosition:inDirections:", "zoomInCursor",
            "setTitle:", "setOpaque:", "NSApplication", "ownMethod:", "glDrawArrays",
            "ordinaryWord", "a sentence: with a colon", "_", "",
        ]
        self.assertEqual(
            check.private_strings(strings, PUBLIC, {"ownMethod:"}),
            ["NSTitlebarContainerThing", "_wantsKeyDownForEvent:", "busyButClickableCursor"],
        )

    def test_destructor_is_compiler_metadata_only_in_the_method_section(self):
        sections = {
            "__cstring": ".cxx_destruct\n",
            "__objc_methname": ".cxx_destruct\n.cxx_destructExtra\n_privateMethod:\n",
            "__objc_classname": "_NSPrivateWindow\n",
        }

        def listing(*args):
            return sections[args[-2]]

        with patch.object(check, "tool", side_effect=listing):
            strings = check.c_strings("sample", "arm64")
        self.assertEqual(strings, [".cxx_destruct", ".cxx_destructExtra", "_privateMethod:", "_NSPrivateWindow"])
        self.assertIn(".cxx_destruct", check.private_strings(strings, PUBLIC, set(), {".cxx_destruct"}))

    def test_every_part_of_a_method_must_be_public(self):
        self.assertTrue(check.is_public_method("frameResizeCursorFromPosition:inDirections:", PUBLIC))
        self.assertFalse(check.is_public_method("frameResizeCursorFromPosition:withSecret:", PUBLIC))
        self.assertFalse(check.is_public_method("setSecret:", PUBLIC))

    def test_a_network_function_is_found_and_a_public_name_does_not_excuse_it(self):
        listing = imported(("connect", "libSystem"), ("OBJC_CLASS_$_NSURLSession", "Foundation"), ("open", "libSystem"))
        self.assertEqual(check.network_imports(listing), ["OBJC_CLASS_$_NSURLSession", "connect"])
        swift = imported(("$sSo12NSURLSessionC10FoundationE4data3forXYZ", "libswiftFoundation"),
                         ("$s7Network12NWConnectionC5startXYZ", "Network"), ("$s8StoreKit7ProductVMa", "StoreKit"))
        self.assertEqual(len(check.network_imports(swift)), 2)

    def test_a_function_that_the_linker_did_not_find_is_named(self):
        listing = imported(("open", "libSystem")) + (
            "                 (undefined) external _CGSMainConnectionID (dynamically looked up)\n"
        )
        self.assertEqual(check.unresolved_imports(listing), ["CGSMainConnectionID"])

    def test_a_plain_word_is_private_when_the_system_has_it_as_a_method(self):
        methods = {"canEnterFullScreenMode", "title", "setPreferredImageVisibility:", "ownMethod:"}
        strings = [*methods, "ordinaryWord"]
        self.assertEqual(check.private_strings(strings, PUBLIC, {"ownMethod:"}), [])
        self.assertEqual(check.private_strings(strings, PUBLIC, {"ownMethod:"}, methods), ["canEnterFullScreenMode"])

    def test_only_public_libraries_may_be_linked(self):
        listing = (
            "ArcForge.app/Contents/MacOS/arcforge:\n"
            "\t/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit (compatibility version 45.0.0)\n"
            "\t/usr/lib/libobjc.A.dylib (compatibility version 1.0.0)\n"
            "\t/usr/lib/swift/libswiftCore.dylib (compatibility version 1.0.0)\n"
            "\t/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight (compatibility version 64.0.0)\n"
            "\t@rpath/libhelper.dylib (compatibility version 1.0.0)\n"
        )
        self.assertEqual(check.private_libraries(listing), [
            "/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight", "@rpath/libhelper.dylib",
        ])

    def test_arcforge_methods_come_from_its_source(self):
        own = check.own_methods()
        self.assertIn("archiveFileService:userData:error:", own)
        self.assertIn("insertBackTab:", own)
        # Only the published properties of the Swift part begin like this.
        self.assertIn("_prices", own)
        self.assertNotIn("_wantsKeyDownForEvent:", own)

    def test_the_names_in_a_swift_symbol_must_be_public(self):
        meanings = {
            "$s8StoreKit7ProductVMa": "type metadata accessor for StoreKit.Product",
            "$s8StoreKit6SecretVMa": "type metadata accessor for StoreKit.Secret",
        }
        listing = imported(*((symbol, "StoreKit") for symbol in meanings), ("swift_retain", "libswiftCore"),
                           ("_swift_FORCE_LOAD_$_swiftOSLog", "libswiftOSLog"), ("swift_retain", "libother"))
        found = check.private_imports(listing, PUBLIC | {"StoreKit", "Product"}, demangle=lambda _: meanings)
        self.assertEqual(found, ["type metadata accessor for StoreKit.Secret from StoreKit", "swift_retain from libother"])


@unittest.skipUnless(sys.platform == "darwin", "builds programs for macOS")
class ProgramTests(unittest.TestCase):
    """Small programs that App Review would refuse. None of them is started."""

    @classmethod
    def setUpClass(cls):
        sdk = Path(check.tool("xcrun", "--sdk", "macosx", "--show-sdk-path").strip())
        cls.names = check.public_names(sdk), check.own_methods(), check.system_methods(sdk)

    def problems(self, source, *options):
        with tempfile.TemporaryDirectory() as folder:
            application = Path(folder) / "Test.app"
            program = application / "Contents/MacOS/test"
            program.parent.mkdir(parents=True)
            subprocess.run(
                ["xcrun", "clang", "-w", "-x", "objective-c", "-", "-o", program, "-fno-stack-protector",
                 "-fno-objc-convert-messages-to-runtime-calls", *options],
                input=source, text=True, check=True,
            )
            return [problem.partition(") ")[2] or problem for problem in check.check(application, *self.names)]

    def test_a_program_with_public_names_passes(self):
        self.assertEqual(self.problems("""
            #import <AppKit/AppKit.h>
            int main(void) { [NSApplication.sharedApplication.mainWindow setTitle:@"canceled"]; return 0; }
        """, "-framework", "AppKit"), [])

    def test_a_private_function_is_found_however_it_is_reached(self):
        direct = "extern int CGSMainConnectionID(void); int main(void) { return CGSMainConnectionID(); }"
        self.assertEqual(self.problems(direct, "-framework", "CoreGraphics"),
                         ["imports CGSMainConnectionID from CoreGraphics, which no public header has"])
        self.assertEqual(self.problems(direct, "-Wl,-undefined,dynamic_lookup"),
                         ["looks for CGSMainConnectionID only when it starts"])
        self.assertEqual(self.problems("""
            #include <dlfcn.h>
            int main(void) {
                return dlsym(dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", 1), "x") != 0;
            }
        """), ["Contents/MacOS/test names a private framework"])

    def test_private_methods_are_found_by_the_names_of_this_system(self):
        methods = ["_URLsWithEvent:", "_agent_setFullScreenHidden:forSpaceID:", "canEnterFullScreenMode"]
        if missing := set(methods) - self.names[2]:
            self.skipTest(f"this macOS has no {sorted(missing)}")
        calls = "".join(f'found += [NSApp respondsToSelector:sel_registerName("{name}")];' for name in methods)
        self.assertEqual(
            self.problems("#import <AppKit/AppKit.h>\nint main(void) { int found = 0; " + calls + " return found; }",
                          "-framework", "AppKit"),
            [f"names {name}, which no public header has" for name in methods],
        )

    def test_the_network_is_found_in_functions_and_in_names(self):
        self.assertEqual(self.problems("""
            #import <Foundation/Foundation.h>
            #import <objc/runtime.h>
            int main(void) {  // objc2 looks a class up like this
                id session = [objc_getClass("NSURLSession") sharedSession];
                return [NSData dataWithContentsOfURL:[NSURL URLWithString:@"x"]].length + (session != nil);
            }
        """, "-framework", "Foundation"), [
            "names NSURLSession, which uses the network", "names dataWithContentsOfURL:, which uses the network",
        ])
        functions = [
            "CFHostStartInfoResolution", "CFReadStreamCreateForHTTPRequest", "connectx", "gethostbyaddr",
            "gethostbyname2", "nw_browser_create", "nw_connection_group_create", "recvmsg", "sendmsg",
        ]
        uses = "".join(f"void *use_{name} = (void *){name};\n" for name in functions)
        self.assertEqual(self.problems(f"""
            #import <CoreServices/CoreServices.h>
            #import <Network/Network.h>
            #import <netdb.h>
            #import <sys/socket.h>
            {uses}
            int main(void) {{ return 0; }}
        """, "-framework", "CoreServices", "-framework", "Network"),
            [f"imports the network function {name}" for name in functions])


if __name__ == "__main__":
    unittest.main()
