"""Assemble small ELF and COFF objects with section names as C++ has them, and
check the names and the data with objdump. No code is run."""

import argparse
from pathlib import Path
import subprocess

NAME = "_ZN8ArcForge7Section" + "ILi1ELi2ELi3EE" * 24 + "4nameEv"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, **kwargs).stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--elf-prefix", default="", help="prefix of binutils for ELF")
    parser.add_argument("--pe-prefix", default="x86_64-w64-mingw32-")
    args = parser.parse_args()
    args.out.mkdir()
    data = '.ascii "A line of blue text.\\n"\n'
    elf = args.out / "long-names.o"
    run(args.elf_prefix + "as", "-o", elf, "-",
        input=f'.section .text.{NAME},"a"\n{data}'.encode())
    assert f".text.{NAME}" in run(args.elf_prefix + "objdump", "-h", "-w", elf).decode()
    for name, options in (("long-names.obj", []), ("many-sections.obj", ["-mbig-obj"])):
        coff = args.out / name
        run(args.pe_prefix + "as", *options, "-o", coff, "-",
            input=f'.section .rdata${NAME},"dr"\n{data}'.encode())
        assert f".rdata${NAME}" in run(args.pe_prefix + "objdump", "-h", coff).decode()
    for path in args.out.iterdir():
        assert b"A line of blue text.\n" in path.read_bytes()
        print(path.name, path.stat().st_size)


if __name__ == "__main__":
    main()
