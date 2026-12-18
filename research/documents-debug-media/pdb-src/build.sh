#!/bin/sh
# Builds sample.pdb in the current directory with LLVM 19.1.7 (Debian trixie).
# The objects and the image are by-products; only the PDB is committed.
set -eu
for name in main helper; do
  clang-19 --target=x86_64-pc-windows-msvc -O0 -g -gcodeview -ffreestanding \
    -fdebug-prefix-map="$PWD"='C:\work' -gno-codeview-command-line \
    -Xclang -gsrc-hash=sha256 -c "$name.c" -o "$name.obj"
done
lld-link-19 /nologo /debug /entry:entry /subsystem:console /nodefaultlib /Brepro \
  /natvis:view.natvis /pdbstream:notes=shared.h /pdbstream:sourcelink=sourcelink.json \
  /pdbsourcepath:'C:\work' /pdbaltpath:sample.pdb /pdb:sample.pdb /out:sample.exe main.obj helper.obj
