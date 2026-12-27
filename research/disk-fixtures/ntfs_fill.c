/* Fill an NTFS image without mounting it, with libntfs-3g.
 *
 *   gcc -o ntfs_fill ntfs_fill.c -lntfs-3g
 *   ntfs_fill IMAGE < commands
 *
 * One command a line, its fields separated by tabs. PATH starts at the root
 * and has no slash in front; SOURCE is a file on this system.
 *
 *   dir PATH              a folder
 *   file PATH SOURCE      a file with the data of SOURCE
 *   packed PATH SOURCE    the same, compressed by NTFS
 *   hole PATH SIZE        a sparse file without data
 *   poke PATH AT SOURCE   write the data of SOURCE at offset AT of a file
 *   stream PATH NAME SOURCE   an alternate data stream
 *   link PATH OLD         another name of the file OLD
 *   short PATH NAME       a DOS name for PATH
 *   reparse PATH SOURCE   the reparse point in SOURCE, with its header
 *   attributes PATH HEX   set these file attributes
 *   time PATH SECONDS     all times, in seconds since 1970
 */
/* The headers of libntfs-3g ask for these. */
#define HAVE_ERRNO_H 1
#define HAVE_FCNTL_H 1
#define HAVE_STDINT_H 1
#define HAVE_STDIO_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRING_H 1
#define HAVE_STRUCT_STAT_ST_MTIM 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#define HAVE_TIME_H 1
#define HAVE_UNISTD_H 1

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <ntfs-3g/compat.h>
#include <ntfs-3g/types.h>
#include <ntfs-3g/volume.h>
#include <ntfs-3g/inode.h>
#include <ntfs-3g/dir.h>
#include <ntfs-3g/attrib.h>
#include <ntfs-3g/unistr.h>
#include <ntfs-3g/layout.h>
#include <ntfs-3g/ntfstime.h>
#include <ntfs-3g/reparse.h>

static ntfs_volume *vol;

static void die(const char *what, const char *path)
{
	fprintf(stderr, "%s %s: %s\n", what, path, strerror(errno));
	exit(1);
}

static ntfs_inode *find(const char *path)
{
	ntfs_inode *ni = *path ? ntfs_pathname_to_inode(vol, NULL, path)
			       : ntfs_inode_open(vol, FILE_root);
	if (!ni)
		die("find", path);
	return ni;
}

/* The folder of PATH, and its last name in UTF-16. */
static ntfs_inode *parent(const char *path, ntfschar **name, int *length)
{
	char *copy = strdup(path), *slash = strrchr(copy, '/');
	const char *last = slash ? slash + 1 : copy;
	ntfs_inode *dir;

	*name = NULL;
	*length = ntfs_mbstoucs(last, name);
	if (*length <= 0)
		die("name", path);
	if (slash)
		*slash = 0;
	dir = find(slash ? copy : "");
	free(copy);
	return dir;
}

static char *slurp(const char *source, size_t *size)
{
	int fd = open(source, O_RDONLY);
	struct stat st;
	char *data;

	if (fd < 0 || fstat(fd, &st))
		die("open", source);
	data = malloc(st.st_size + 1);
	if (read(fd, data, st.st_size) != st.st_size)
		die("read", source);
	close(fd);
	*size = st.st_size;
	return data;
}

static void put(ntfs_inode *ni, ntfschar *name, int length, s64 at, const char *source)
{
	size_t size, done = 0;
	char *data = slurp(source, &size);
	ntfs_attr *na;

	if (length && ntfs_attr_add(ni, AT_DATA, name, length, NULL, 0))
		die("add stream", source);
	na = ntfs_attr_open(ni, AT_DATA, length ? name : AT_UNNAMED, length);
	if (!na)
		die("open stream", source);
	while (done < size) {
		size_t step = size - done < 65536 ? size - done : 65536;
		s64 n = ntfs_attr_pwrite(na, at + done, step, data + done);

		if (n <= 0)
			die("write", source);
		done += n;
	}
	if (NAttrCompressed(na))
		ntfs_attr_pclose(na);
	ntfs_attr_close(na);
	free(data);
}

static ntfs_inode *create(const char *path, int folder, int packed)
{
	ntfschar *name;
	int length;
	ntfs_inode *dir = parent(path, &name, &length), *ni;
	le32 before = dir->flags;

	/* A new file inherits compression from its folder. */
	if (packed)
		dir->flags |= FILE_ATTR_COMPRESSED;
	ni = ntfs_create(dir, const_cpu_to_le32(0), name, length, folder ? S_IFDIR : S_IFREG);
	if (!ni)
		die("create", path);
	dir->flags = before;
	NInoSetDirty(ni);
	if (ntfs_inode_close_in_dir(ni, dir) || ntfs_inode_close(dir))
		die("close", path);
	free(name);
	return find(path);
}

int main(int argc, char **argv)
{
	char line[16384];

	if (argc != 2)
		return 2;
	ntfs_set_char_encoding("C.UTF-8");
	vol = ntfs_mount(argv[1], 0);
	if (!vol)
		die("mount", argv[1]);
	NVolSetCompression(vol);
	while (fgets(line, sizeof line, stdin)) {
		char *f[4] = { "", "", "", "" }, *next = line;
		ntfs_inode *ni = NULL;
		int i;

		line[strcspn(line, "\n")] = 0;
		for (i = 0; i < 4 && next; i++)
			f[i] = strsep(&next, "\t");
		if (!strcmp(f[0], "dir")) {
			ni = create(f[1], 1, 0);
		} else if (!strcmp(f[0], "file") || !strcmp(f[0], "packed")) {
			ni = create(f[1], 0, f[0][0] == 'p');
			put(ni, NULL, 0, 0, f[2]);
		} else if (!strcmp(f[0], "hole")) {
			ntfs_attr *na;

			ni = create(f[1], 0, 0);
			na = ntfs_attr_open(ni, AT_DATA, AT_UNNAMED, 0);
			if (!na || ntfs_attr_truncate(na, strtoll(f[2], NULL, 0)))
				die("extend", f[1]);
			ntfs_attr_close(na);
		} else if (!strcmp(f[0], "poke")) {
			ni = find(f[1]);
			put(ni, NULL, 0, strtoll(f[2], NULL, 0), f[3]);
		} else if (!strcmp(f[0], "stream")) {
			ntfschar *name = NULL;
			int length = ntfs_mbstoucs(f[2], &name);

			ni = find(f[1]);
			put(ni, name, length, 0, f[3]);
			free(name);
		} else if (!strcmp(f[0], "link")) {
			ntfschar *name;
			int length;
			ntfs_inode *dir = parent(f[1], &name, &length), *old = find(f[2]);

			if (ntfs_link(old, dir, name, length))
				die("link", f[1]);
			if (ntfs_inode_close_in_dir(old, dir) || ntfs_inode_close(dir))
				die("close", f[1]);
			free(name);
			continue;
		} else if (!strcmp(f[0], "short")) {
			ntfschar *name;
			int length;
			ntfs_inode *dir = parent(f[1], &name, &length);

			/* It closes both. */
			if (ntfs_set_ntfs_dos_name(find(f[1]), dir, f[2], strlen(f[2]), 0))
				die("short name", f[1]);
			free(name);
			continue;
		} else if (!strcmp(f[0], "reparse")) {
			size_t size;
			char *data = slurp(f[2], &size);

			ni = find(f[1]);
			if (ntfs_set_ntfs_reparse_data(ni, data, size, 0))
				die("reparse", f[1]);
			free(data);
		} else if (!strcmp(f[0], "attributes")) {
			ni = find(f[1]);
			ni->flags |= cpu_to_le32(strtoul(f[2], NULL, 16));
			NInoFileNameSetDirty(ni);
			NInoSetDirty(ni);
		} else if (!strcmp(f[0], "time")) {
			struct timespec at = { strtoll(f[2], NULL, 0), 0 };

			ni = find(f[1]);
			ni->creation_time = timespec2ntfs(at);
			ni->last_data_change_time = ni->creation_time;
			ni->last_mft_change_time = ni->creation_time;
			ni->last_access_time = ni->creation_time;
			NInoFileNameSetDirty(ni);
			NInoSetDirty(ni);
		} else {
			fprintf(stderr, "unknown command: %s\n", f[0]);
			return 2;
		}
		if (ni && ntfs_inode_close(ni))
			die("close", f[1]);
	}
	if (ntfs_umount(vol, FALSE))
		die("unmount", argv[1]);
	return 0;
}
