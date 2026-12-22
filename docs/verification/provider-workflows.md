# Provider workflows

These tests exercise [detection and nesting](../architecture.md#sources-detection-and-nesting) through the same registry used to open user files. They run in the ordinary core suite. From the repository root, run

```sh
cargo test --locked -p arcforge-core -- switching_between_installer mapped_partition_reads nested_save_
```

All five tests passed in the full edition on Debian on ARM64 and x86-64 with Rust 1.100.1. The wider run below passed 112 tests on each host. Neither run executed an installer or mounted the test image.

```sh
cargo test --locked -p arcforge-core -- archive::provider_tests::nsis:: archive::source::tests::filesystems:: archive::source::tests::partitions:: nested_save_
cargo clippy --locked -p arcforge-core --all-targets --all-features -- -D warnings
```

## Two views of one installer

The [NSIS fixture generator](../../research/installer-fixtures/nsis.py) puts the file payload after a resource-only PE image. The [view test](../../crates/core/src/archive/provider_tests/nsis.rs) opens `solid-lzma.bin` as an installer, selects the PE alternative, then reopens the installer through the PE view's alternatives. Each open creates a distinct snapshot. Returning to the installer restores its location and metadata revision. Each reader exports its own entry by ID, even after the selection has changed. The French RCDATA resource contains `Carnet` and a newline. Both installer reads recover the 80 repetitions in the second guide. The original bytes stay intact.

## A partition with real bytes beyond its end

The [mapped image test](../../crates/core/src/archive/source/tests/filesystems.rs) appends a physical sector to `journal.img` without extending the MBR partition. It observes every positional read at the backing source. The disk reader may read the entire image. Opening the partition narrows the allowed interval to 2,880 sectors of 512 bytes starting at sector 2,048. The test allows zero temporary bytes. It drops the parent and checks a long file name, an empty file, a text file and a multi-cluster pattern. A second boot sector claiming 2,881 sectors must fail before reading any of the extra bytes.

## Saving one of two identically named children

The [nested save tests](../../crates/core/src/archive/source/tests.rs) rename a file in the second of two `child.zip` entries. They stage the replacement by entry ID through `middle.zip`, publish a separate outer archive and reopen both paths. The first member stays byte-identical. The second matches the edited copy. A separate case cancels the save from its review callback after the staging copy has passed verification. The original and the edited child keep their bytes. The destination directory contains exactly the same names as before the save. A different parent, a conflicting edit or a changed child is also refused.
