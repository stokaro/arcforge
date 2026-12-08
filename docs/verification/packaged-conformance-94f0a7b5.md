# Packaged archive conformance

Source `94f0a7b51c29084ba99c6d5e24564bff873a0547`

| Target | Package | SHA-256 |
| --- | --- | --- |
| `x86_64-unknown-linux-gnu` | `arcforge-0.1.0-dev-x86_64-unknown-linux-gnu.tar.gz` | `b955877197856cc835688587ee567f0ec35256ee7bf6a292e395168ad9b5dce9` |
| `aarch64-unknown-linux-gnu` | `arcforge-0.1.0-dev-aarch64-unknown-linux-gnu.tar.gz` | `daa2d53cd7a9c713fc954fd422b8121c9f646b05c1b3a2e46395618684a555f8` |
| `x86_64-pc-windows-msvc` | `arcforge-0.1.0-dev-x86_64-pc-windows-msvc.zip` | `892b58575abcd66e70d9b7580a40d86a4c4858a7bdd10b5f5d9ce108d69b6b9a` |
| `aarch64-pc-windows-msvc` | `arcforge-0.1.0-dev-aarch64-pc-windows-msvc.zip` | `f77b3632008e81c9574d72a66a5a95936b772919334bcba6091ae99698dda4be` |
| `x86_64-apple-darwin` | `arcforge-0.1.0-dev-x86_64-apple-darwin.zip` | `bd02d663fd44b5e1399e10a55fd5e51ed815046151bea52e59dca29f97c64063` |
| `aarch64-apple-darwin` | `arcforge-0.1.0-dev-aarch64-apple-darwin.zip` | `20a74407265800b95152829860d53fb4577b4fd1051e8da84320084189aedea7` |

## Checks passed on every listed target

- ZIP and ZIP64 structure from listing, with payload checks in Test and Extract. ZIP also covers byte-exact same-name exports and staged creation and rewriting. Split ZIP opens from every volume and resumes when the original missing volume is supplied.
- Solid LZMA2 7z reference. Listing checks structure. Preview, test, and extraction check member payloads. An independent 7-Zip reader checks the package's created archive.
- USTAR in plain TAR and seven compressed variants. Plain PAX and GNU cases exercise long Unicode names. Independent readers check written and rewritten payloads.

## Coverage limits

- Plain TAR and Brotli-wrapped TAR report payload integrity as unverified. Preview and extraction compare payload bytes against the reference in both cases.
- Brotli-wrapped TAR refuses Rename.
- The optional materialized ZIP64 offset and count checks were not required for this report.

## Verification run

The six packaged artifacts and their reports came from the completed
[native CI run](https://github.com/stokaro/arcforge/actions/runs/48156330890).
The report command from [tooling revision 2baf94d0](https://github.com/stokaro/arcforge/commit/2baf94d0fb1ad64d14eb6dac00a522d494901648)
verified all 18 original files against a checkout of the package source
shown above. Requiring materialized ZIP64 offsets from the same package
set correctly failed and produced no success report. The regular bundle
verification runs each native executable on its own target in CI. The
local aggregate replay verified the retained reports and bundle contents.
