#!/usr/bin/env python3
"""Check that a store application uses only public macOS API and no network.

App Review accepts public API only (guideline 2.5.1), and App Store Connect
looks for the names of private functions and methods in an upload. This does
the same before an upload, for every architecture of every executable:

- each imported function or variable must be in a header of the macOS SDK and
  come from a public framework or library,
- each Objective-C method and class name among the strings must be in a header,
  or belong to ArcForge,
- no string may lead to a private framework, and no function may be left for
  the start of the program to find,
- no known function, class or method that opens a network connection may be
  there, because the privacy answers and the review notes say that the store
  apps have none.

This finds known names early and is no proof. A program can put a name together
while it runs. What keeps a store app from the network is the App Sandbox: the
entitlements have no permission for it, and mas_package.py compares them.

It reads the executables and runs none of them. A few names are right although
no header has them. They are listed below with the reason.
"""

import argparse
from pathlib import Path
import re
import subprocess
import sys
import tempfile


# Used by contract of the compiler or of Xcode, without a header.
CONTRACT = {
    **dict.fromkeys((
        "objc_alloc", "objc_autorelease", "objc_autoreleasePoolPop", "objc_autoreleasePoolPush",
        "objc_autoreleaseReturnValue", "objc_copyWeak", "objc_destroyWeak", "objc_initWeak",
        "objc_loadWeakRetained", "objc_release", "objc_retain", "objc_retainAutoreleasedReturnValue",
    ), "the ARC runtime, which Clang documents and calls"),
    "__bzero": "the zeroing function of libSystem that LLVM calls on Intel",
    "NSExtensionMain": "the entry point that Xcode gives every app extension",
    # The Swift part of the store (crates/store-macos) brings these.
    **dict.fromkeys(("objc_allocWithZone", "objc_msgSendSuper2", "objc_opt_self", "_objc_empty_cache",
                     "_TtCs12_SwiftObject"), "the Objective-C runtime, which the Swift compiler calls"),
    **dict.fromkeys(("__chkstk_darwin", "__stack_chk_fail", "__stack_chk_guard"),
                    "the checks of the stack, which the compiler adds"),
    **dict.fromkeys(("_ZdlPv", "_Znwm"), "new and delete of C++"),
    "voucher_adopt": "called by the library for older systems that Xcode links into Swift programs",
}
# The runtime of Swift, which the compiler calls.
SWIFT_RUNTIME = re.compile(r"_?swift_(?:FORCE_LOAD_\$_)?[A-Za-z0-9_]+")
# What `swift-demangle` says around the names of a symbol.
SWIFT_WORDS = frozenset("""
    accessor allocating allocator associated async at base conformance constructor default demangled descriptor dispatch
    enum extension for function getter global in infix init initializer inout instantiation is lazy metaclass metadata
    method modify module nominal of offset opaque operator owned pattern pointer postfix prefix property protocol read
    requirement requirements result self setter some static subscript table thunk throws to type unsafeAddressor
    unsafeMutableAddressor value variable wrapped where witness case class direct field reflection some A B C D
    Builtin UnknownObject any borrowing consuming sending nonisolated isolated mutating rethrows typed
""".split())
NETWORK = frozenset((
    "accept", "bind", "connect", "connectx", "getaddrinfo", "gethostbyaddr", "gethostbyname", "gethostbyname2",
    "listen", "recvfrom", "recvmsg", "sendmsg", "sendto", "socket",
    "nw_browser_create", "nw_connection_create", "nw_connection_group_create", "nw_listener_create",
    "CFHostStartInfoResolution", "CFReadStreamCreateForHTTPRequest", "CFSocketCreate",
    "CFStreamCreatePairWithSocketToHost", "OBJC_CLASS_$_NSURLSession", "OBJC_CLASS_$_NSURLConnection",
))
# objc2 asks for a class by its name, so there is no import of it.
NETWORK_NAMES = frozenset((
    "NSURLConnection", "NSURLDownload", "NSURLSession", "dataTaskWithURL:", "dataWithContentsOfURL:",
    "downloadTaskWithURL:", "initWithContentsOfURL:", "sendSynchronousRequest:returningResponse:error:",
    "stringWithContentsOfURL:encoding:error:",
))
PRIVATE_FRAMEWORKS = b"/PrivateFrameworks/"
# Methods that winit defines on classes of its own. ArcForge's own are read
# from its source. No header has either.
WINIT_METHODS = frozenset(("frameDidChange:", "insertBackTab:"))
DEFINED_METHOD = re.compile(r"\bmethod(?:_id)?\(([A-Za-z_][A-Za-z0-9_:]*)\)")
# Public API of a later SDK than the one that builds the store apps. ArcForge
# asks whether the system has it before it calls it.
LATER_SDK = frozenset(("setPreferredImageVisibility:",))  # NSMenuItem, macOS 27
# The OpenGL functions that glow looks for by name. The public framework
# answers for those it has.
OPENGL = re.compile(r"gl[A-Z][A-Za-z0-9]*")
LIBRARY = re.compile(
    r"/System/Library/Frameworks/[A-Za-z]+\.framework/|/usr/lib/(?:swift/libswift)?[A-Za-z0-9.+_-]+\.dylib$")
SWIFT_PROPERTY = re.compile(r"@Published (?:private(?:\(set\))? )?var ([A-Za-z]+)")
IDENTIFIER = re.compile(rb"[A-Za-z_$][A-Za-z0-9_$]*")
METHOD = re.compile(r"_*[a-z][A-Za-z0-9]*(?::(?:[A-Za-z][A-Za-z0-9]*:)*)?")
CLASS = re.compile(r"_?(?:NS|CA|CG|CF|CT|QL|LS|UN|UT|AX|WK|MTL|CGS|SLS)[A-Z][A-Za-z0-9]+")
VARIANTS = re.compile(r"\$(?:INODE64|NOCANCEL|UNIX2003|DARWIN_EXTSN).*")


ROOT = Path(__file__).resolve().parent.parent


class CheckError(Exception):
    """The application cannot be checked."""


def tool(*arguments):
    result = subprocess.run([str(value) for value in arguments], capture_output=True, check=False)
    if result.returncode:
        detail = result.stderr.decode(errors="replace").strip()
        raise CheckError(f"{arguments[0]} {arguments[1]} failed: {detail}")
    return result.stdout.decode(errors="replace")


def public_names(sdk):
    """Every identifier in the headers and interface files of the SDK."""
    names = set()
    for folder in ("System/Library/Frameworks", "usr/include", "usr/lib/swift"):
        for path in (sdk / folder).rglob("*"):
            if path.suffix in (".h", ".swiftinterface") and path.is_file():
                names.update(IDENTIFIER.findall(path.read_bytes()))
    if len(names) < 100_000:
        raise CheckError(f"{sdk} has too few headers to compare with")
    return {name.decode() for name in names}


def own_methods(root=ROOT):
    """The methods that ArcForge defines on Objective-C classes of its own."""
    names = set(WINIT_METHODS)
    for path in sorted(root.glob("crates/*/src/**/*.rs")):
        names.update(DEFINED_METHOD.findall(path.read_text(encoding="utf-8")))
    # Swift stores a published property under its name with an underscore.
    for path in sorted(root.glob("crates/*/swift/*.swift")):
        names.update(f"_{name}" for name in SWIFT_PROPERTY.findall(path.read_text(encoding="utf-8")))
    return names


def is_public_method(name, public):
    """Whether each part of the method's name is in a header. A header has a
    property as `title` or `isOpaque`, and not its setter `setTitle:`."""
    for part in filter(None, name.split(":")):
        candidates = [part]
        if part.startswith("set") and part[3:4].isupper():
            property_name = part[3:]
            candidates += [property_name, property_name[0].lower() + property_name[1:], f"is{property_name}"]
        if not any(candidate in public for candidate in candidates):
            return False
    return True


def demangled(symbols):
    """What each mangled Swift symbol says."""
    result = subprocess.run(["xcrun", "swift-demangle", "--compact"], input="\n".join(symbols), capture_output=True,
                            text=True, check=False)
    lines = result.stdout.splitlines()
    if result.returncode or len(lines) != len(symbols):
        raise CheckError("swift-demangle does not read the Swift symbols")
    return dict(zip(symbols, lines))


def is_public_swift(text, public):
    """Whether every name in a demangled symbol is in a header or in the public
    interface of a Swift module, which leaves out what only Apple may use."""
    names = re.findall(r"[A-Za-z_][A-Za-z0-9_]*", text)
    return all(name in public or name in SWIFT_WORDS for name in names)


def private_imports(listing, public, demangle=demangled):
    """What `nm -m -u` shows that no header has. A class or a constant of
    Objective-C is imported as OBJC_CLASS_$_Name."""
    found = []
    imports = re.findall(r"external _(\S+) \(from ([^)]+)\)", listing)
    swift = sorted({symbol for symbol, _ in imports if symbol.startswith("$s")})
    meanings = demangle(swift) if swift else {}
    for symbol, library in imports:
        if symbol in meanings:
            if not is_public_swift(meanings[symbol], public):
                found.append(f"{meanings[symbol]} from {library}")
            continue
        if library.startswith("libswift") and SWIFT_RUNTIME.fullmatch(symbol):
            continue
        # Apple Clang targets this libSystem stack probe on x86_64 when
        # a frame spans several pages. nm's Mach-O prefix is already gone.
        if library == "libSystem" and symbol == "___chkstk_darwin":
            continue
        name = VARIANTS.sub("", symbol)
        name = re.sub(r"^OBJC_(?:CLASS|METACLASS|EHTYPE|IVAR)_\$_", "", name)
        if name not in public and name not in CONTRACT:
            found.append(f"{name} from {library}")
    return found


def unresolved_imports(listing):
    """Functions that the linker did not find, and let through for the start of the
    program: `-undefined dynamic_lookup`."""
    return re.findall(r"external _(\S+) \(dynamically looked up\)", listing)


def network_imports(listing):
    symbols = {VARIANTS.sub("", symbol) for symbol in re.findall(r"external _(\S+) \(from", listing)}
    swift = {symbol for symbol in symbols if symbol.startswith("$s7Network") or symbol.startswith("$s") and "URLSession" in symbol}
    return sorted(symbols & NETWORK | swift)


def system_methods(sdk):
    """Every method that the Objective-C classes of this Mac have, public or not."""
    with tempfile.TemporaryDirectory(prefix="arcforge-methods-") as name:
        program = Path(name) / "methods"
        tool("xcrun", "clang", "-w", "-isysroot", sdk, ROOT / "scripts/macos_objc_methods.m", "-o", program,
             "-framework", "AppKit", "-framework", "Quartz")
        methods = frozenset(tool(program, "all").splitlines())
    if len(methods) < 50_000:
        raise CheckError("this Mac names too few methods to compare with")
    return methods


def private_strings(strings, public, own, methods=frozenset()):
    """Names of methods and classes among the C strings that no header has.
    A plain word is not taken for a method: it needs an underscore in front, a
    colon, or the capital letter that such a name has in the middle, unless it is
    one of `methods`, those of the system."""
    found = []
    for text in sorted(set(strings)):
        if text in methods:
            if text not in own | LATER_SDK and not is_public_method(text, public):
                found.append(text)
        elif CLASS.fullmatch(text):
            if text not in public:
                found.append(text)
        elif METHOD.fullmatch(text) and (text[0] == "_" or ":" in text or text.endswith("Cursor")):
            if text not in own | LATER_SDK and not OPENGL.fullmatch(text) and not is_public_method(text, public):
                found.append(text)
    return found


def private_libraries(listing):
    """The libraries of `otool -L`, after the line with the file's own name."""
    names = [line.split(" (", 1)[0].strip() for line in listing.splitlines()[1:]]
    return [name for name in names if not LIBRARY.match(name)]


def c_strings(executable, architecture):
    """The C strings of one slice, where both Clang and rustc put the names of
    methods. `otool` prints an address before each."""
    strings = []
    for section in ("__cstring", "__objc_methname", "__objc_classname"):
        listing = tool("otool", "-arch", architecture, "-X", "-v", "-s", "__TEXT", section, executable)
        for line in listing.splitlines():
            text = re.sub(r"^[0-9a-f]{8,16}\s+", "", line)
            # Swift emits this destructor for the refresh task stored by
            # LevelsWindow. A literal string remains subject to the check.
            if section == "__objc_methname" and text == ".cxx_destruct":
                continue
            strings.append(text)
    return strings


def executables(application):
    """Every Mach-O file in the bundle, wherever it is."""
    magic = {b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf"}
    found = []
    for path in sorted(application.rglob("*")):
        if path.is_file() and not path.is_symlink():
            with path.open("rb") as source:
                if source.read(4) in magic:
                    found.append(path)
    if not found:
        raise CheckError(f"{application} has no executable")
    return found


def check(application, public, own, methods=frozenset()):
    """What is wrong with the application, one sentence each."""
    problems = []
    for executable in executables(application):
        name = executable.relative_to(application)
        # Also in a string that has no end of its own, as those of Rust.
        if PRIVATE_FRAMEWORKS in executable.read_bytes():
            problems.append(f"{name} names a private framework")
        for architecture in tool("lipo", "-archs", executable).split():
            place = f"{name} ({architecture})"
            imports = tool("nm", "-arch", architecture, "-m", "-u", executable)
            problems += [f"{place} imports {value}, which no public header has"
                         for value in private_imports(imports, public)]
            problems += [f"{place} imports the network function {value}" for value in network_imports(imports)]
            problems += [f"{place} looks for {value} only when it starts" for value in unresolved_imports(imports)]
            strings = c_strings(executable, architecture)
            problems += [f"{place} names {value}, which no public header has"
                         for value in private_strings(strings, public, own, methods)]
            problems += [f"{place} names {value}, which uses the network"
                         for value in sorted(NETWORK_NAMES.intersection(strings))]
            libraries = tool("otool", "-arch", architecture, "-L", executable)
            problems += [f"{place} links {value}, which is not a public library"
                         for value in private_libraries(libraries)]
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("application", type=Path, nargs="+", help="the .app bundle of a store edition")
    parser.add_argument("--sdk", type=Path, help="the macOS SDK whose headers count as public (default: xcrun's)")
    args = parser.parse_args(argv)
    try:
        sdk = args.sdk or Path(tool("xcrun", "--sdk", "macosx", "--show-sdk-path").strip())
        public, methods = public_names(sdk), system_methods(sdk)
        problems = [f"{application.name}: {problem}" for application in args.application
                    for problem in check(application, public, own_methods(), methods)]
    except (CheckError, OSError) as error:
        print(f"Public API check: {error}", file=sys.stderr)
        return 1
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        print(f"{len(problems)} uses that App Review can refuse (guideline 2.5.1).", file=sys.stderr)
        return 1
    print("No private API and no use of the network found: " + ", ".join(application.name for application in args.application))
    return 0


if __name__ == "__main__":
    sys.exit(main())
