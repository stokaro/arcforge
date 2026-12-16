# Package variants

These fixtures contain only public test data. Run the following reference
commands from a scratch copy of this directory. They are for maintainers.
ArcForge uses its own readers.

## RPM 6 file digests

`sha3-files.rpm` was built twice with identical output by rpmbuild 6.1.0 on
Ubuntu 26.10 ARM64. Its build host and time are fixed. The text package is
architecture independent and contains no installation scripts.

```sh
export SOURCE_DATE_EPOCH=1782907200
rpmbuild -bb \
  --define "_topdir $PWD" \
  --define '_buildhost example.invalid' \
  --define '_binary_filedigest_algorithm 12' \
  --define '_rpmformat 6' \
  --define 'use_source_date_epoch_as_buildtime 1' \
  --define 'clamp_mtime_to_source_date_epoch 1' \
  --define '_binary_payload w6.gzdio' sample.spec
file=RPMS/noarch/archive-checks-1-1.noarch.rpm
cmp sha3-files.rpm "$file"
mkdir -p rpmdb
rpm --dbpath "$PWD/rpmdb" -Kv --nosignature "$file"
rpm --dbpath "$PWD/rpmdb" -qp --qf '%{FILEDIGESTALGO}\n[%{FILENAMES}: %{FILEDIGESTS}\n]' "$file"
rpm2cpio "$file" > payload.cpio
printf 'Morning\n' > one
printf 'Evening\n' > two
for name in one two; do
  bsdtar -xOf payload.cpio "./usr/share/archive-checks/$name" | cmp - "$name"
done
```

The file digest algorithm is 12 (SHA3-256). Python's `hashlib.sha3_256`
independently gave the two values in the reader test. RPM also verified
the header and stored payload. For the uncompressed payload, hash the
decompressed original bytes, including padding. `rpm2cpio` converts RPM
6's stripped member headers and therefore serves only as a reference for
the extracted contents.

## AIX big archives

LLVM 23.1.7 supplied both `llvm-ar` and Clang. Use a fresh directory.
The two object files are inert constants for different AIX targets. The
symbol tables test that the indexes stay out of the member list.

```sh
set -eu
printf 'plain\n' >one
printf 'File in the archive.\n' >'Long file name with spaces.txt'
: >empty
printf 'const int one = 1;\n' | clang --target=powerpc-ibm-aix7.2.0.0 -x c -c -o first.o -
printf 'const int two = 2;\n' | clang --target=powerpc64-ibm-aix7.2.0.0 -x c -c -o second.o -
llvm-ar --format=bigarchive rcD aix-empty.bin
llvm-ar --format=bigarchive rcD aix-files.bin one 'Long file name with spaces.txt' empty
llvm-ar --format=bigarchive rcsD aix-symbols.bin first.o second.o
for file in one 'Long file name with spaces.txt' empty; do
    llvm-ar p aix-files.bin "$file" | cmp - "$file"
done
for file in first.o second.o; do
    llvm-ar p aix-symbols.bin "$file" | cmp - "$file"
done
```

The packaged CLI comparison uses the files before archiving as the reference.
The corpus test checks the text and empty files directly and the SHA-256
of the two object files.
