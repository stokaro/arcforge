# AppImage loader notices and relinking

This development AppImage uses the type-2 runtime with libfuse 3.15.0.
The loader uses the libfuse patch from the pinned type2-runtime source.
ArcForge's extract-and-run patch gives each launch a private extraction
directory, removes it on exit, and preserves the argument terminator.
Libfuse and its use here are covered by the GNU Lesser General Public
License. The full terms and the other linked components' notices are in
`notices/`. The source archives and the exact libfuse patch are in
`source/`. The `link/` directory holds the objects and static libraries
used to link the loader.

On the matching native Alpine 3.22 architecture, install the compiler and
musl versions in `alpine-toolchain.txt`, plus `bash`, `binutils`, `meson`,
`ninja`, `patch`, `tar`, and `xz`. Run `bash relink.sh ./runtime` to rebuild
libfuse from the included source and link it to the supplied object files.
To use your own modified, compatible libfuse source, pass that source
directory as the second argument. You may modify and relink the loader for
your own use, including reverse engineering to debug those modifications
under the libfuse license.

To replace the loader, extract your AppImage with its
`--appimage-extract` option and pass the resulting `squashfs-root` directory
to appimagetool with `--runtime-file ./runtime`. Keep the rebuilt image at
a new destination.
