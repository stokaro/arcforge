/* Write the MPQ fixtures with StormLib (Debian libstorm-dev 9.22).
 *
 *   gcc -o make_mpq make_mpq.c -lstorm && ./make_mpq INPUTS OUT
 *
 * The 1024-byte sectors make data/big.bin span several.
 */
#include <StormLib.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static const char *files[] = {"art/pixels.tga", "data/big.bin", "sound/tone.wav", "text/readme.txt"};

static int make(const char *in, const char *out, const char *name, DWORD version, DWORD list, DWORD flags, DWORD codec)
{
    char path[1024], source[1024], stored[128];
    SFILE_CREATE_MPQ info = {0};
    HANDLE mpq;

    snprintf(path, sizeof path, "%s/%s", out, name);
    unlink(path);
    info.cbSize = sizeof info;
    info.dwMpqVersion = version;
    info.dwFileFlags1 = list; /* 0: no (listfile) */
    info.dwSectorSize = 1024; /* StormLib refuses to open 512 */
    info.dwRawChunkSize = version == 3 ? 0x4000 : 0;
    info.dwMaxFileCount = 8;
    if (!SFileCreateArchive2(path, &info, &mpq))
        return fprintf(stderr, "%s: create %u\n", name, GetLastError());
    for (size_t i = 0; i < 4; i++) {
        snprintf(source, sizeof source, "%s/%s", in, files[i]);
        snprintf(stored, sizeof stored, "%s", files[i]);
        for (char *c = stored; *c; c++)
            if (*c == '/')
                *c = '\\';
        if (!SFileAddFileEx(mpq, source, stored, flags, codec, codec))
            return fprintf(stderr, "%s: add %s %u\n", name, stored, GetLastError());
    }
    return !SFileCloseArchive(mpq);
}

int main(int argc, char **argv)
{
    const DWORD z = MPQ_FILE_COMPRESS, e = MPQ_FILE_ENCRYPTED, x = MPQ_FILE_EXISTS;
    int bad = 0;

    if (argc != 3)
        return fprintf(stderr, "usage: make_mpq INPUTS OUT\n");
#define MAKE(...) bad |= make(argv[1], argv[2], __VA_ARGS__)
    MAKE("v1-zlib.mpq", 0, x, z, MPQ_COMPRESSION_ZLIB);
    MAKE("v1-nolist.mpq", 0, 0, z, MPQ_COMPRESSION_ZLIB);
    MAKE("v1-crypt.mpq", 0, x, z | e | MPQ_FILE_FIX_KEY, MPQ_COMPRESSION_ZLIB);
    MAKE("v1-crypt-nolist.mpq", 0, 0, z | e | MPQ_FILE_FIX_KEY, MPQ_COMPRESSION_ZLIB);
    MAKE("v1-pkware.mpq", 0, x, z, MPQ_COMPRESSION_PKWARE);
    MAKE("v1-huffman.mpq", 0, x, z, MPQ_COMPRESSION_HUFFMANN);
    MAKE("v2-bzip2.mpq", 1, x, z, MPQ_COMPRESSION_BZIP2);
    MAKE("v2-single.mpq", 1, x, z | MPQ_FILE_SINGLE_UNIT, MPQ_COMPRESSION_ZLIB);
    MAKE("v3-sparse.mpq", 2, x, z, MPQ_COMPRESSION_SPARSE);
    /* LZMA is left out: StormLib 9.22 cannot read back the sectors it writes. */
    MAKE("v4-zlib.mpq", 3, x, z, MPQ_COMPRESSION_ZLIB);
    return bad != 0;
}
