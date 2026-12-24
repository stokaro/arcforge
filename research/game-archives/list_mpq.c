/* Prints "SIZE SHA256 LANGUAGE NAME" of every file of an MPQ, as StormLib
 * reads it, and compares the checksums that the archive has.
 *
 *   gcc -I StormLib/src -o list_mpq list_mpq.c libstorm.a -lstdc++ -lcrypto
 *   ./list_mpq FILE.mpq
 */
#include <StormLib.h>
#include <openssl/sha.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    HANDLE archive, find, file;
    SFILE_FIND_DATA found;
    int bad = 0;

    if (argc != 2 || !SFileOpenArchive(argv[1], 0, STREAM_FLAG_READ_ONLY | MPQ_OPEN_CHECK_SECTOR_CRC, &archive)) {
        fprintf(stderr, "cannot open: %u\n", SErrGetLastError());
        return 1;
    }
    find = SFileFindFirstFile(archive, "*", &found, NULL);
    if (!find) {
        fprintf(stderr, "no files: %u\n", SErrGetLastError());
        return 1;
    }
    do {
        unsigned char digest[SHA256_DIGEST_LENGTH];
        DWORD size, got = 0;
        char *data;

        SFileSetLocale(found.lcLocale);
        if (!SFileOpenFileEx(archive, found.cFileName, 0, &file)) {
            printf("%s: cannot open: %u\n", found.cFileName, SErrGetLastError());
            bad = 1;
            continue;
        }
        size = SFileGetFileSize(file, NULL);
        data = malloc(size + 1);
        if (size && !SFileReadFile(file, data, size, &got, NULL)) {
            printf("%s: cannot read: %u\n", found.cFileName, SErrGetLastError());
            bad = 1;
        } else {
            SHA256((unsigned char *)data, got, digest);
            printf("%u ", got);
            for (int i = 0; i < SHA256_DIGEST_LENGTH; i++)
                printf("%02x", digest[i]);
            printf(" %04x %s\n", found.lcLocale, found.cFileName);
        }
        free(data);
        SFileCloseFile(file);
    } while (SFileFindNextFile(find, &found));
    return bad;
}
