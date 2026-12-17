/* List a UDF image with libudfread and copy its files out.
 *
 * udfls IMAGE OUT prints one line per item, "d PATH" or "f SIZE PATH",
 * and writes each file under OUT. It is the independent reader for the
 * UDF fixtures: libudfread is VideoLAN's implementation, not ArcForge's.
 */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <udfread/udfread.h>

static int copy(udfread *udf, const char *path, const char *out) {
    UDFFILE *file = udfread_file_open(udf, path);
    if (!file) {
        fprintf(stderr, "cannot open %s\n", path);
        return 1;
    }
    FILE *target = fopen(out, "wb");
    if (!target) {
        perror(out);
        return 1;
    }
    char buffer[65536];
    int64_t total = 0;
    for (;;) {
        ssize_t n = udfread_file_read(file, buffer, sizeof buffer);
        if (n < 0) {
            fprintf(stderr, "read error in %s\n", path);
            return 1;
        }
        if (n == 0) break;
        fwrite(buffer, 1, (size_t)n, target);
        total += n;
    }
    fclose(target);
    printf("f %lld %s\n", (long long)total, path + 1);
    udfread_file_close(file);
    return 0;
}

static int walk(udfread *udf, const char *path, const char *out) {
    UDFDIR *dir = udfread_opendir(udf, path);
    if (!dir) {
        fprintf(stderr, "cannot open directory %s\n", path);
        return 1;
    }
    struct udfread_dirent entry;
    int failed = 0;
    while (udfread_readdir(dir, &entry)) {
        if (!strcmp(entry.d_name, ".") || !strcmp(entry.d_name, "..")) continue;
        char child[4096], target[8192];
        snprintf(child, sizeof child, "%s%s%s", path, strcmp(path, "/") ? "/" : "", entry.d_name);
        snprintf(target, sizeof target, "%s%s", out, child);
        if (entry.d_type == UDF_DT_DIR) {
            if (mkdir(target, 0755) && errno != EEXIST) {
                perror(target);
                return 1;
            }
            printf("d %s\n", child + 1);
            failed |= walk(udf, child, out);
        } else {
            failed |= copy(udf, child, target);
        }
    }
    udfread_closedir(dir);
    return failed;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: udfls IMAGE OUT\n");
        return 2;
    }
    udfread *udf = udfread_init();
    if (!udf || udfread_open(udf, argv[1]) < 0) {
        fprintf(stderr, "not a UDF image: %s\n", argv[1]);
        return 1;
    }
    printf("volume %s\n", udfread_get_volume_id(udf));
    int failed = walk(udf, "/", argv[2]);
    udfread_close(udf);
    return failed;
}
