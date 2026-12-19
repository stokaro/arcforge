/* Writes every file of an MPQ into a folder with StormLib, for comparison.
 *
 *   gcc -o read_mpq read_mpq.c -lstorm && ./read_mpq FILE.mpq OUT
 *
 * A backslash in a name becomes "_". A file without a known name gets
 * StormLib's own File0000000N.xxx.
 */
#include <StormLib.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    HANDLE archive, find, file;
    SFILE_FIND_DATA found;
    if (argc != 3 || !SFileOpenArchive(argv[1], 0, STREAM_FLAG_READ_ONLY, &archive)) {
        fprintf(stderr, "cannot open the archive: %u\n", GetLastError());
        return 1;
    }
    find = SFileFindFirstFile(archive, "*", &found, NULL);
    if (!find) return 1;
    do {
        char path[4096];
        DWORD size, got = 0;
        snprintf(path, sizeof path, "%s/%s", argv[2], found.cFileName);
        for (char *c = path + strlen(argv[2]) + 1; *c; c++)
            if (*c == '\\' || *c == '/') *c = '_';
        if (!SFileOpenFileEx(archive, found.cFileName, 0, &file)) {
            printf("%s: cannot open: %u\n", found.cFileName, GetLastError());
            continue;
        }
        size = SFileGetFileSize(file, NULL);
        char *data = malloc(size + 1);
        if (size && !SFileReadFile(file, data, size, &got, NULL))
            printf("%s: cannot read: %u\n", found.cFileName, GetLastError());
        FILE *out = fopen(path, "wb");
        if (!out || fwrite(data, 1, got, out) != got || fclose(out)) return 1;
        free(data);
        SFileCloseFile(file);
    } while (SFileFindNextFile(find, &found));
    SFileFindClose(find);
    SFileCloseArchive(archive);
    return 0;
}
