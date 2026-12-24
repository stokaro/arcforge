/* Write the MPQ files of tests/fixtures/game-engines that make_mpq.c does not
 * write, with StormLib d60b7e6. The headers of its src folder are needed.
 *
 *   gcc -I StormLib/src -o make_more_mpq make_more_mpq.c libstorm.a -lstdc++
 *   ./make_more_mpq INPUTS OUT
 *
 * INPUTS also needs the sounds that wrap_mpq.py writes, and OUT must not have
 * files of these names.
 */
#include <StormLib.h>
#include <stdio.h>
#include <string.h>

static const char *inputs, *outputs;

static HANDLE create(const char *name, DWORD version, DWORD attributes, DWORD sector)
{
    char path[1024];
    SFILE_CREATE_MPQ info = {0};
    HANDLE mpq = NULL;

    snprintf(path, sizeof path, "%s/%s", outputs, name);
    info.cbSize = sizeof info;
    info.dwMpqVersion = version;
    info.dwFileFlags1 = MPQ_FILE_DEFAULT_INTERNAL;
    info.dwFileFlags2 = attributes ? MPQ_FILE_DEFAULT_INTERNAL : 0;
    info.dwAttrFlags = attributes;
    info.dwSectorSize = sector;
    info.dwRawChunkSize = version == 3 ? 0x4000 : 0;
    info.dwMaxFileCount = 8;
    if (!SFileCreateArchive2(path, &info, &mpq))
        fprintf(stderr, "%s: create %u\n", name, SErrGetLastError());
    return mpq;
}

static int add(HANDLE mpq, const char *input, const char *name, LCID language, DWORD flags, DWORD first, DWORD next)
{
    char path[1024];
    int done;

    snprintf(path, sizeof path, "%s/%s", inputs, input);
    SFileSetLocale(language);
    done = SFileAddFileEx(mpq, path, name, flags, first, next);
    SFileSetLocale(0);
    if (!done)
        fprintf(stderr, "%s: add %u\n", name, SErrGetLastError());
    return done;
}

static int four(HANDLE mpq, DWORD flags, DWORD codec)
{
    return add(mpq, "art/pixels.tga", "art\\pixels.tga", 0, flags, codec, codec)
        && add(mpq, "data/big.bin", "data\\big.bin", 0, flags, codec, codec)
        && add(mpq, "sound/tone.wav", "sound\\tone.wav", 0, flags, codec, codec)
        && add(mpq, "text/readme.txt", "text\\readme.txt", 0, flags, codec, codec);
}

int main(int argc, char **argv)
{
    const DWORD z = MPQ_FILE_COMPRESS, h = MPQ_COMPRESSION_HUFFMANN;
    const DWORD mono = MPQ_COMPRESSION_ADPCM_MONO, stereo = MPQ_COMPRESSION_ADPCM_STEREO;
    const DWORD zlib = MPQ_COMPRESSION_ZLIB, pkware = MPQ_COMPRESSION_PKWARE;
    HANDLE mpq;
    int ok = 1;

    if (argc != 3)
        return fprintf(stderr, "usage: make_more_mpq INPUTS OUT\n");
    inputs = argv[1];
    outputs = argv[2];

    /* One name in three languages. */
    mpq = create("v1-languages.mpq", 0, 0, 1024);
    ok &= add(mpq, "text/readme.txt", "text\\readme.txt", 0, z, zlib, zlib);
    ok &= add(mpq, "art/pixels.tga", "text\\readme.txt", 0x407, z, zlib, zlib);
    ok &= add(mpq, "sound/tone.wav", "text\\readme.txt", 0x413, z, zlib, zlib);
    ok &= add(mpq, "data/big.bin", "data\\big.bin", 0x409, z | MPQ_FILE_ENCRYPTED, zlib, zlib);
    ok &= SFileCloseArchive(mpq);

    /* The method of the flag "imploded", without a codec byte. */
    mpq = create("v1-imploded.mpq", 0, 0, 1024);
    ok &= four(mpq, MPQ_FILE_IMPLODE, pkware) && SFileCloseArchive(mpq);

    /* Sound: the header is packed without loss, and the samples with ADPCM. */
    mpq = create("v1-sound.mpq", 0, 0, 1024);
    ok &= add(mpq, "sound/mono.wav", "sound\\mono.wav", 0, z, pkware, mono | h);
    ok &= add(mpq, "sound/stereo.wav", "sound\\stereo.wav", 0, z, pkware, stereo | h);
    ok &= add(mpq, "sound/mono.wav", "sound\\mono-plain.wav", 0, z, zlib, mono);
    ok &= add(mpq, "sound/stereo.wav", "sound\\stereo-plain.wav", 0, z, zlib, stereo);
    /* ADPCM has whole samples only, so the last byte is lost. */
    ok &= add(mpq, "sound/odd.wav", "sound\\odd.wav", 0, z, zlib, mono | h);
    ok &= SFileCloseArchive(mpq);

    /* StormLib puts an archive after what the file has, and wrap_mpq.py wrote
     * the 512 bytes of a map. */
    mpq = create("warcraft3.w3x", 0, 0, 1024);
    ok &= four(mpq, z, zlib) && SFileCloseArchive(mpq);

    mpq = create("v4-lzma.mpq", 3, 0, 1024);
    ok &= four(mpq, z, MPQ_COMPRESSION_LZMA) && SFileCloseArchive(mpq);

    /* Every checksum: of each sector, and CRC-32, time and MD5 of each file. */
    mpq = create("v2-checksums.mpq", 1, MPQ_ATTRIBUTE_CRC32 | MPQ_ATTRIBUTE_FILETIME | MPQ_ATTRIBUTE_MD5, 1024);
    ok &= four(mpq, z | MPQ_FILE_SECTOR_CRC, zlib) && SFileCloseArchive(mpq);
    mpq = create("v1-checksums.mpq", 0, 0, 1024);
    ok &= four(mpq, z | MPQ_FILE_SECTOR_CRC | MPQ_FILE_ENCRYPTED, zlib) && SFileCloseArchive(mpq);
    return !ok;
}
