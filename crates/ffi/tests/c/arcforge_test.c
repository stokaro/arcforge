/*
 * A C program built against an ArcForge library package. It creates,
 * lists, tests, extracts and edits archives through the C ABI and checks
 * the archive-safety contract: limits, cancellation, path containment and
 * an unchanged source after a failed or canceled update.
 *
 * Usage: arcforge_test WORK_DIR [CAPABILITIES_JSON]
 *   WORK_DIR           an empty folder the test writes in
 *   CAPABILITIES_JSON  where to write the library's capability report
 *
 * `cargo xtask verify-library` builds and runs it; the exit status is 0
 * when every check passes.
 */

#include "arcforge.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <direct.h>
#define make_dir(path) _mkdir(path)
#else
#include <sys/stat.h>
#define make_dir(path) mkdir(path, 0755)
#endif

static int failures = 0;
static const char *work = NULL;

#define CHECK(condition, ...)                                                  \
  do {                                                                         \
    if (!(condition)) {                                                        \
      fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__);                     \
      fprintf(stderr, __VA_ARGS__);                                            \
      fputc('\n', stderr);                                                     \
      failures++;                                                              \
    }                                                                          \
  } while (0)

/* A path under the work folder, in one of four rotating buffers: copy it
 * to keep it past three more calls. */
static const char *at(const char *name) {
  static char buffers[4][4096];
  static int next = 0;
  char *buffer = buffers[next];
  next = (next + 1) % 4;
  snprintf(buffer, sizeof buffers[0], "%s/%s", work, name);
  return buffer;
}

static void expect(const arcforge_job *job, arcforge_status got,
                   arcforge_status want, const char *what) {
  if (got == want) {
    printf("ok   %s\n", what);
    return;
  }
  const char *message = job != NULL ? arcforge_job_message(job) : NULL;
  fprintf(stderr, "FAIL %s: %s, wanted %s: %s\n", what,
          arcforge_status_name(got), arcforge_status_name(want),
          message != NULL ? message : "(no job)");
  failures++;
}

static int write_file(const char *path, const unsigned char *data,
                      size_t size) {
  FILE *file = fopen(path, "wb");
  if (file == NULL) {
    return 0;
  }
  size_t written = fwrite(data, 1, size, file);
  return fclose(file) == 0 && written == size;
}

/* The whole file, or NULL; the caller frees it. */
static unsigned char *read_file(const char *path, size_t *size) {
  FILE *file = fopen(path, "rb");
  if (file == NULL) {
    return NULL;
  }
  size_t capacity = 1 << 16, length = 0;
  unsigned char *data = malloc(capacity);
  size_t count;
  while (data != NULL &&
         (count = fread(data + length, 1, capacity - length, file)) > 0) {
    length += count;
    if (length == capacity) {
      unsigned char *larger = realloc(data, capacity * 2);
      if (larger == NULL) {
        free(data);
        data = NULL;
        break;
      }
      data = larger;
      capacity *= 2;
    }
  }
  fclose(file);
  *size = length;
  return data;
}

static int exists(const char *path) {
  FILE *file = fopen(path, "rb");
  if (file == NULL) {
    return 0;
  }
  fclose(file);
  return 1;
}

static int same_file(const unsigned char *data, size_t size,
                     const char *path) {
  size_t now_size = 0;
  unsigned char *now = read_file(path, &now_size);
  int same = now != NULL && now_size == size && memcmp(now, data, size) == 0;
  free(now);
  return same;
}

static unsigned long crc32_of(const unsigned char *data, size_t size) {
  unsigned long crc = 0xFFFFFFFFul;
  for (size_t i = 0; i < size; i++) {
    crc ^= data[i];
    for (int bit = 0; bit < 8; bit++) {
      crc = (crc >> 1) ^ (0xEDB88320ul & (0ul - (crc & 1ul)));
    }
  }
  return crc ^ 0xFFFFFFFFul;
}

static void put16(unsigned char **out, unsigned value) {
  *(*out)++ = (unsigned char)(value & 0xFF);
  *(*out)++ = (unsigned char)((value >> 8) & 0xFF);
}

static void put32(unsigned char **out, unsigned long value) {
  put16(out, (unsigned)(value & 0xFFFF));
  put16(out, (unsigned)((value >> 16) & 0xFFFF));
}

/* Some filesystems cannot store these pairs. Write a two-entry, UTF-8,
 * stored ZIP directly. Fixed headers and the end record take 174 bytes. */
static int write_pair(const char *path, const char *const names[2],
                      const char *const texts[2]) {
  for (int i = 0; i < 2; i++) {
    if (strlen(names[i]) > 64 || strlen(texts[i]) > 32)
      return 0;
  }
  unsigned char buffer[512];
  unsigned char *out = buffer;
  unsigned long offsets[2];
  for (int i = 0; i < 2; i++) {
    size_t name = strlen(names[i]), size = strlen(texts[i]);
    offsets[i] = (unsigned long)(out - buffer);
    put32(&out, 0x04034b50ul);
    put16(&out, 20);
    put16(&out, 0x800);
    put16(&out, 0);
    put16(&out, 0);
    put16(&out, 0x21);
    put32(&out, crc32_of((const unsigned char *)texts[i], size));
    put32(&out, (unsigned long)size);
    put32(&out, (unsigned long)size);
    put16(&out, (unsigned)name);
    put16(&out, 0);
    memcpy(out, names[i], name);
    out += name;
    memcpy(out, texts[i], size);
    out += size;
  }
  unsigned char *central = out;
  for (int i = 0; i < 2; i++) {
    size_t name = strlen(names[i]), size = strlen(texts[i]);
    put32(&out, 0x02014b50ul);
    put16(&out, 0x0314);
    put16(&out, 20);
    put16(&out, 0x800);
    put16(&out, 0);
    put16(&out, 0);
    put16(&out, 0x21);
    put32(&out, crc32_of((const unsigned char *)texts[i], size));
    put32(&out, (unsigned long)size);
    put32(&out, (unsigned long)size);
    put16(&out, (unsigned)name);
    put16(&out, 0);
    put16(&out, 0);
    put16(&out, 0);
    put16(&out, 0);
    put32(&out, 0100644ul << 16);
    put32(&out, offsets[i]);
    memcpy(out, names[i], name);
    out += name;
  }
  unsigned long central_size = (unsigned long)(out - central);
  unsigned long central_start = (unsigned long)(central - buffer);
  put32(&out, 0x06054b50ul);
  put16(&out, 0);
  put16(&out, 0);
  put16(&out, 2);
  put16(&out, 2);
  put32(&out, central_size);
  put32(&out, central_start);
  put16(&out, 0);
  return write_file(path, buffer, (size_t)(out - buffer));
}

/* The entry whose path is `path`, or 0 when there is none. */
static int find_entry(const arcforge_archive *archive, const char *path,
                      arcforge_entry *found) {
  size_t count = arcforge_archive_entry_count(archive);
  for (size_t i = 0; i < count; i++) {
    arcforge_entry entry;
    if (arcforge_archive_entry(archive, i, &entry) == ARCFORGE_STATUS_OK &&
        strcmp(entry.path, path) == 0) {
      *found = entry;
      return 1;
    }
  }
  return 0;
}

static void write_inputs(void) {
  CHECK(make_dir(at("input")) == 0, "cannot create %s", at("input"));
  CHECK(make_dir(at("input/docs")) == 0, "cannot create input/docs");
  const char *readme = "hello from arcforge\n";
  CHECK(write_file(at("input/readme.txt"), (const unsigned char *)readme,
                   strlen(readme)),
        "cannot write readme.txt");
  /* Four MiB that do not compress to nothing, so that limits and
   * cancellation meet the data before the end. */
  size_t size = 4u << 20;
  unsigned char *data = malloc(size);
  CHECK(data != NULL, "out of memory");
  if (data == NULL) {
    return;
  }
  unsigned long state = 0x2545F491ul;
  for (size_t i = 0; i < size; i++) {
    state = state * 1103515245ul + 12345ul;
    data[i] = (unsigned char)(state >> 16);
  }
  CHECK(write_file(at("input/docs/data.bin"), data, size),
        "cannot write data.bin");
  free(data);
}

static void check_version(void) {
  const char *version = arcforge_version();
  CHECK(version != NULL && version[0] != '\0', "no version");
  CHECK(arcforge_abi_version() == 0, "ABI version %u",
        (unsigned)arcforge_abi_version());
  CHECK(strcmp(arcforge_status_name(ARCFORGE_STATUS_CANCELED),
               "ARCFORGE_STATUS_CANCELED") == 0,
        "status name");
  CHECK(strcmp(arcforge_status_name(12345), "ARCFORGE_STATUS_UNKNOWN") == 0,
        "unknown status name");
  printf("ok   version %s, ABI %u\n", version, (unsigned)arcforge_abi_version());
}

static void check_create(arcforge_job *job) {
  char input[4096];
  snprintf(input, sizeof input, "%s", at("input"));
  const char *inputs[1] = {input};
  arcforge_create_result created;
  memset(&created, 0, sizeof created);
  expect(job, arcforge_create(job, inputs, 1, at("sample.zip"), NULL, &created),
         ARCFORGE_STATUS_OK, "create a ZIP");
  CHECK(created.files == 2, "the ZIP holds %llu files",
        (unsigned long long)created.files);
  CHECK(created.bytes_written > 0, "the ZIP is empty");
  CHECK(arcforge_job_warning_count(job) == 0 &&
            arcforge_job_warning(job, 0) == NULL,
        "a ZIP of plain files gave a warning");
  expect(job, arcforge_create(job, inputs, 1, at("sample.zip"), NULL, NULL),
         ARCFORGE_STATUS_DESTINATION_EXISTS, "create over an existing file");

  arcforge_create_options options;
  memset(&options, 0, sizeof options);
  options.format = ARCFORGE_FORMAT_SEVEN_ZIP;
  options.level = -1;
  expect(job, arcforge_create(job, inputs, 1, at("sample.7z"), &options, NULL),
         ARCFORGE_STATUS_OK, "create a 7z archive");
  options.format = ARCFORGE_FORMAT_TAR_GZ;
  options.level = 9;
  expect(job,
         arcforge_create(job, inputs, 1, at("sample.tar.gz"), &options, NULL),
         ARCFORGE_STATUS_OK, "create a TAR in gzip");
  options.format = 42;
  expect(job, arcforge_create(job, inputs, 1, at("bad.zip"), &options, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse an unknown format");
  options.format = ARCFORGE_FORMAT_ZIP;
  options.level = 12;
  expect(job, arcforge_create(job, inputs, 1, at("bad.zip"), &options, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse a level above 9");
  expect(job, arcforge_create(job, NULL, 0, at("bad.zip"), NULL, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse no inputs");
  CHECK(!exists(at("bad.zip")), "a refused create left bad.zip");
}

static void check_folder(arcforge_job *job, const arcforge_archive *archive) {
  arcforge_folder *tree = NULL;
  expect(job, arcforge_archive_folder(job, archive, 99, &tree),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "reject an unknown folder profile");
  CHECK(tree == NULL, "a failed folder build published a handle");
  expect(job, arcforge_archive_folder(job, archive,
                                     ARCFORGE_FOLDER_PLATFORM_WINDOWS, &tree),
         ARCFORGE_STATUS_OK, "build a read-only archive folder");
  if (tree == NULL) {
    return;
  }
  arcforge_folder_item item;
  const uint64_t root = ARCFORGE_FOLDER_ROOT;
  const uint64_t input = arcforge_folder_lookup(tree, root, "INPUT");
  const uint64_t doc = arcforge_folder_lookup(tree, input, "README.TXT");
  CHECK(input && doc && arcforge_folder_child(tree, root, 0) == input,
        "resolve implicit or explicit parent");
  CHECK(arcforge_folder_get(tree, doc, &item) == ARCFORGE_STATUS_OK &&
            item.parent == input && item.id == doc &&
            item.kind == ARCFORGE_ENTRY_KIND_FILE &&
            item.name_length == 10 && memcmp(item.name, "readme.txt", 10) == 0 &&
            (item.flags & ARCFORGE_FOLDER_HAS_SIZE) && item.size == 20 &&
            (item.flags & ARCFORGE_FOLDER_HAS_ENTRY) &&
            arcforge_folder_for_entry(tree, item.entry_id) == doc,
        "ordinary file, metadata and original entry");
  CHECK(arcforge_folder_get(tree, root, &item) == ARCFORGE_STATUS_OK &&
            !item.parent && item.child_count == 1 &&
            !(item.flags & ARCFORGE_FOLDER_HAS_ENTRY),
        "root with one child");
  CHECK(arcforge_folder_get(tree, root, NULL) ==
            ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_folder_get(tree, 0, &item) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_folder_get(NULL, root, &item) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT,
        "refuse an invalid result or unknown handle");
  CHECK(!arcforge_folder_for_entry(tree, UINT64_MAX) &&
            !arcforge_folder_lookup(tree, root, "input/readme.txt") &&
            !arcforge_folder_lookup(tree, root, NULL) &&
            !arcforge_folder_child(tree, root, SIZE_MAX) &&
            !arcforge_folder_child(tree, doc, 0),
        "missing items and invalid indices have no ID");
  CHECK(!arcforge_folder_omission_count(tree), "unexpected omission");
  arcforge_folder_free(tree);
  arcforge_folder_free(NULL);
}

static void check_cache(arcforge_job *job, arcforge_cache *cache,
                        uint64_t readme, uint64_t large) {
  unsigned char buffer[12];
  memset(buffer, 0xcc, sizeof buffer);
  bool hit = true;
  size_t count = 99;
  uint64_t decoded = 99;
  CHECK(arcforge_cache_read_at(job, cache, readme, 0, buffer, sizeof buffer,
                              &count, &hit) == ARCFORGE_STATUS_OK &&
            !hit && !count && buffer[0] == 0xcc,
        "an unprepared cache does not decode on a miss");
  CHECK(arcforge_cache_prepare(job, cache, NULL, 1, &decoded) ==
            ARCFORGE_STATUS_INVALID_ARGUMENT && !decoded &&
            arcforge_cache_prepare(job, cache, &readme, 1, NULL) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_cache_prepare(job, NULL, &readme, 1, &decoded) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT,
        "invalid cache arguments");
  CHECK(arcforge_cache_read_at(job, cache, UINT64_MAX, 0, buffer, 1, &count,
                              &hit) == ARCFORGE_STATUS_INVALID_ARGUMENT &&
            !hit && !count,
        "an unknown entry is an error, not a miss");
  expect(job, arcforge_cache_prepare(job, cache, &readme, 1, &decoded),
         ARCFORGE_STATUS_OK, "decode after closing the archive");
  CHECK(decoded == 1 && arcforge_cache_files(cache) == 1 &&
            arcforge_cache_bytes(cache) == 20,
        "one complete copy");
  CHECK(arcforge_cache_prepare(job, cache, &readme, 1, &decoded) ==
            ARCFORGE_STATUS_OK && decoded == 0,
        "the same entry does not decode twice");
  CHECK(arcforge_cache_prepare(job, cache, &large, 1, &decoded) ==
            ARCFORGE_STATUS_LIMIT_EXCEEDED &&
            !decoded && arcforge_cache_bytes(cache) == 20,
        "an oversize request does not evict the earlier entry");
  CHECK(arcforge_cache_read_at(job, cache, readme, 11, buffer, sizeof buffer,
                              &count, &hit) == ARCFORGE_STATUS_OK &&
            hit && count == 9 && memcmp(buffer, "arcforge\n", 9) == 0 &&
            buffer[9] == 0xcc,
        "a short read of the prepared bytes");
  CHECK(arcforge_cache_read_at(job, cache, readme, 20, buffer, sizeof buffer,
                              &count, &hit) == ARCFORGE_STATUS_OK &&
            hit && count == 0 &&
            arcforge_cache_read_at(job, cache, readme, 0, NULL, 0, &count,
                                   &hit) == ARCFORGE_STATUS_OK && hit && !count,
        "EOF and empty requests are hits");
  CHECK(arcforge_cache_read_at(job, cache, readme, 0, NULL, 1, &count, &hit) ==
            ARCFORGE_STATUS_INVALID_ARGUMENT && !hit && !count &&
            arcforge_cache_read_at(job, cache, readme, 0, buffer, 1, NULL,
                                   &hit) == ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_cache_read_at(job, cache, readme, 0, buffer, 1, &count,
                                   NULL) == ARCFORGE_STATUS_INVALID_ARGUMENT &&
            buffer[0] == 'a',
        "invalid read arguments preserve the buffer");
  arcforge_cache_clear(cache);
  CHECK(!arcforge_cache_files(cache) && !arcforge_cache_bytes(cache) &&
            arcforge_cache_read_at(job, cache, readme, 0, buffer, 1, &count,
                                   &hit) == ARCFORGE_STATUS_OK && !hit && !count,
        "clear releases the copy");
  arcforge_cache_free(cache);
  arcforge_cache_free(NULL);
}

static void check_listing(arcforge_job *job, const char *name,
                          const char *format) {
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at(name), NULL, &archive),
         ARCFORGE_STATUS_OK, name);
  if (archive == NULL) {
    return;
  }
  check_folder(job, archive);
  CHECK(strcmp(arcforge_archive_format(archive), format) == 0,
        "%s has format %s", name, arcforge_archive_format(archive));
  arcforge_entry entry;
  CHECK(find_entry(archive, "input/readme.txt", &entry),
        "%s lists no input/readme.txt", name);
  CHECK(entry.kind == ARCFORGE_ENTRY_KIND_FILE, "readme.txt kind %u",
        (unsigned)entry.kind);
  CHECK((entry.flags & ARCFORGE_ENTRY_HAS_SIZE) && entry.size == 20,
        "readme.txt size %llu", (unsigned long long)entry.size);
  CHECK(entry.path_length == strlen("input/readme.txt"), "path length %zu",
        entry.path_length);
  const uint64_t readme = entry.id;
  CHECK(find_entry(archive, "input/docs/data.bin", &entry) &&
            entry.size == (4u << 20),
        "%s lists no 4 MiB data.bin", name);
  const uint64_t large = entry.id;
  CHECK(arcforge_archive_entry(archive, arcforge_archive_entry_count(archive),
                               &entry) == ARCFORGE_STATUS_INVALID_ARGUMENT,
        "an entry past the end");
  CHECK(arcforge_archive_supports(archive, ARCFORGE_OPERATION_LIST) &&
            arcforge_archive_supports(archive, ARCFORGE_OPERATION_EXTRACT),
        "%s cannot be listed or extracted", name);
  CHECK(!arcforge_archive_supports(archive, 99), "operation 99 is supported");

  arcforge_test_result tested;
  memset(&tested, 0, sizeof tested);
  expect(job, arcforge_archive_test(job, archive, &tested), ARCFORGE_STATUS_OK,
         "test the archive");
  CHECK(tested.outcome == ARCFORGE_TEST_OUTCOME_VERIFIED,
        "%s test outcome %u", name, (unsigned)tested.outcome);
  arcforge_cache *cache = NULL;
  expect(job, arcforge_archive_cache(job, archive, 1, 20, &cache),
         ARCFORGE_STATUS_OK, "create a private cache");
  arcforge_archive_free(archive);
  if (cache)
    check_cache(job, cache, readme, large);
}

static void check_extraction(arcforge_job *job, arcforge_archive *archive) {
  arcforge_extract_result extracted;
  memset(&extracted, 0, sizeof extracted);
  expect(job,
         arcforge_archive_extract(job, archive, at("out"), NULL, &extracted),
         ARCFORGE_STATUS_OK, "extract into a new folder");
  CHECK(extracted.files_written == 2 && extracted.verified,
        "extracted %llu files, verified %d",
        (unsigned long long)extracted.files_written, (int)extracted.verified);
  const char *readme = "hello from arcforge\n";
  CHECK(same_file((const unsigned char *)readme, strlen(readme),
                  at("out/input/readme.txt")),
        "out/input/readme.txt differs");

  expect(job, arcforge_archive_extract(job, archive, at("out"), NULL, NULL),
         ARCFORGE_STATUS_DESTINATION_EXISTS,
         "refuse a new folder that exists");

  arcforge_extract_options options;
  memset(&options, 0, sizeof options);
  options.into_existing = 1;
  options.on_conflict = ARCFORGE_CONFLICT_STOP;
  expect(job, arcforge_archive_extract(job, archive, at("out"), &options, NULL),
         ARCFORGE_STATUS_DESTINATION_EXISTS, "stop at an existing file");
  options.on_conflict = ARCFORGE_CONFLICT_SKIP;
  memset(&extracted, 0, sizeof extracted);
  expect(job,
         arcforge_archive_extract(job, archive, at("out"), &options, &extracted),
         ARCFORGE_STATUS_OK, "skip existing files");
  CHECK(extracted.files_written == 0, "wrote %llu files over existing ones",
        (unsigned long long)extracted.files_written);
  options.on_conflict = 7;
  expect(job, arcforge_archive_extract(job, archive, at("out"), &options, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse an unknown conflict choice");

  arcforge_entry readme_entry;
  if (find_entry(archive, "input/readme.txt", &readme_entry)) {
    memset(&options, 0, sizeof options);
    options.entries = &readme_entry.id;
    options.entry_count = 1;
    memset(&extracted, 0, sizeof extracted);
    expect(job,
           arcforge_archive_extract(job, archive, at("one"), &options,
                                    &extracted),
           ARCFORGE_STATUS_OK, "extract one entry");
    CHECK(extracted.files_written == 1 && !exists(at("one/input/docs/data.bin")),
          "extracting one entry wrote %llu files",
          (unsigned long long)extracted.files_written);
  }
}

static void check_limits(arcforge_archive *archive) {
  arcforge_job *job = arcforge_job_new();
  arcforge_limits limits;
  memset(&limits, 0, sizeof limits);
  limits.max_output_bytes = 1024;
  expect(job, arcforge_job_set_limits(job, &limits), ARCFORGE_STATUS_OK,
         "set limits");
  expect(job, arcforge_archive_extract(job, archive, at("limited"), NULL, NULL),
         ARCFORGE_STATUS_LIMIT_EXCEEDED, "stop extraction at the output limit");
  size_t size = 0;
  unsigned char *written = read_file(at("limited/input/docs/data.bin"), &size);
  CHECK(written == NULL || size <= 1024,
        "the limit let %zu bytes of data.bin through", size);
  free(written);
  expect(job, arcforge_job_set_limits(job, NULL), ARCFORGE_STATUS_OK,
         "remove limits");
  expect(job, arcforge_archive_extract(job, archive, at("unlimited"), NULL, NULL),
         ARCFORGE_STATUS_OK, "extract once the limit is gone");
  arcforge_job_free(job);
}

struct cancel_state {
  arcforge_job *job;
  unsigned calls;
};

static void cancel_at_first_report(const arcforge_progress *progress,
                                   void *user_data) {
  struct cancel_state *state = user_data;
  if (progress != NULL && progress->phase >= ARCFORGE_PHASE_OPENING) {
    state->calls++;
    arcforge_job_cancel(state->job);
  }
}

static void check_cancellation(arcforge_archive *archive) {
  struct cancel_state state;
  state.job = arcforge_job_new();
  state.calls = 0;
  expect(state.job,
         arcforge_job_set_progress(state.job, cancel_at_first_report, &state),
         ARCFORGE_STATUS_OK, "set a progress callback");
  expect(state.job,
         arcforge_archive_extract(state.job, archive, at("canceled"), NULL,
                                  NULL),
         ARCFORGE_STATUS_CANCELED, "cancel extraction from the callback");
  CHECK(state.calls > 0, "the progress callback never ran");
  expect(state.job, arcforge_archive_test(state.job, archive, NULL),
         ARCFORGE_STATUS_CANCELED, "a canceled job stays canceled");
  arcforge_job_free(state.job);
}

static void check_reads(arcforge_job *job, arcforge_reads *reads) {
  arcforge_member *member = NULL;
  CHECK(arcforge_reads_open(job, reads, 0, NULL) ==
            ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_reads_open(job, NULL, 0, &member) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT && !member,
        "an invalid open has no member");
  expect(job, arcforge_reads_open(job, reads, 0, &member), ARCFORGE_STATUS_OK,
         "open a stored member after closing the archive");
  arcforge_reads_free(reads);
  if (!member)
    return;
  unsigned char buffer[8];
  size_t count = 99;
  memset(buffer, 0xee, sizeof buffer);
  CHECK(arcforge_member_size(member) == 4 &&
            arcforge_member_read_at(job, member, 1, buffer, sizeof buffer,
                                    &count) == ARCFORGE_STATUS_OK &&
            count == 3 && memcmp(buffer, "ine", 3) == 0 && buffer[3] == 0xee,
        "a short read stops at the end of the entry");
  CHECK(arcforge_member_read_at(job, member, UINT64_MAX, buffer, sizeof buffer,
                                &count) == ARCFORGE_STATUS_OK && !count &&
            arcforge_member_read_at(job, member, 0, NULL, 0, &count) ==
                ARCFORGE_STATUS_OK && !count,
        "EOF and empty requests");
  CHECK(arcforge_member_read_at(job, member, 0, NULL, 1, &count) ==
            ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_member_read_at(job, member, 0, buffer, 1, NULL) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT &&
            arcforge_member_read_at(job, NULL, 0, buffer, 1, &count) ==
                ARCFORGE_STATUS_INVALID_ARGUMENT,
        "invalid read arguments");
  arcforge_limits limits;
  memset(&limits, 0, sizeof limits);
  limits.max_read_bytes = 1;
  count = 99;
  CHECK(arcforge_job_set_limits(job, &limits) == ARCFORGE_STATUS_OK &&
            arcforge_member_read_at(job, member, 0, buffer, 4, &count) ==
                ARCFORGE_STATUS_LIMIT_EXCEEDED &&
            !count && memcmp(buffer, "ine", 3) == 0 && buffer[3] == 0xee,
        "a failed read leaves the output untouched");
  CHECK(arcforge_member_read_at(job, member, 0, buffer, 1, &count) ==
            ARCFORGE_STATUS_OK && count == 1 && buffer[0] == 'f' &&
            arcforge_job_set_limits(job, NULL) == ARCFORGE_STATUS_OK,
        "an independent next read succeeds");
  arcforge_member_free(member);
  arcforge_member_free(NULL);
  arcforge_reads_free(NULL);
}

/* The file manager can ask for a different spelling from the spelling
 * in the ZIP. Both entries must keep their own data after a collision. */
static void check_folder_names(arcforge_job *job) {
  static const char *names[] = {"M\xc3\xbcnchen.txt", "Mu\xcc\x88nchen.txt"};
  static const char *texts[] = {"first", "second"};
  static const struct {
    arcforge_folder_platform profile;
    const char *queries[2];
  } cases[] = {
      {ARCFORGE_FOLDER_PLATFORM_MAC_OS,
       {"Mu\xcc\x88nchen.txt", "M\xc3\xbcnchen (1).txt"}},
      {ARCFORGE_FOLDER_PLATFORM_WINDOWS,
       {"M\xc3\x9cNCHEN.TXT", "MU\xcc\x88NCHEN (1).TXT"}},
      {ARCFORGE_FOLDER_PLATFORM_LINUX,
       {"M\xc3\xbcnchen.txt", "Mu\xcc\x88nchen.txt"}},
  };
  CHECK(write_pair(at("names.zip"), names, texts), "cannot write names.zip");
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("names.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "open a ZIP with NFC and NFD spellings");
  CHECK(archive != NULL, "expected the archive with both spellings");
  if (archive == NULL)
    return;
  arcforge_reads *reads = NULL;
  expect(job, arcforge_archive_reads(job, archive, &reads), ARCFORGE_STATUS_OK,
         "start one shared read session for both spellings");
  CHECK(reads != NULL, "expected a shared read session");
  for (size_t n = 0; reads && n < sizeof cases / sizeof cases[0]; n++) {
    arcforge_folder *tree = NULL;
    expect(job, arcforge_archive_folder(job, archive, cases[n].profile, &tree),
           ARCFORGE_STATUS_OK, "index both spellings");
    CHECK(tree != NULL, "profile %zu returned no folder index", n);
    if (tree == NULL)
      continue;
    if (cases[n].profile == ARCFORGE_FOLDER_PLATFORM_MAC_OS) {
      CHECK(!arcforge_folder_lookup(tree, ARCFORGE_FOLDER_ROOT,
                                    "m\xc3\xbcnchen.txt"),
            "the Mac archive profile keeps case distinctions");
    }
    for (size_t i = 0; i < 2; i++) {
      const uint64_t id = arcforge_folder_lookup(
          tree, ARCFORGE_FOLDER_ROOT, cases[n].queries[i]);
      arcforge_folder_item item;
      if (!id || id != arcforge_folder_for_entry(tree, i) ||
          arcforge_folder_get(tree, id, &item) != ARCFORGE_STATUS_OK ||
          !(item.flags & ARCFORGE_FOLDER_HAS_DATA) || item.data_entry_id != i) {
        CHECK(0, "profile %zu did not find entry %zu", n, i);
        continue;
      }
      arcforge_member *member = NULL;
      expect(job, arcforge_reads_open(job, reads, item.data_entry_id, &member),
             ARCFORGE_STATUS_OK, "read the entry by its payload ID");
      CHECK(member != NULL, "profile %zu returned no reader for entry %zu", n, i);
      if (member != NULL) {
        unsigned char bytes[16];
        size_t count = 0;
        CHECK(arcforge_member_read_at(job, member, 0, bytes, sizeof bytes,
                                      &count) == ARCFORGE_STATUS_OK &&
                  count == strlen(texts[i]) && !memcmp(bytes, texts[i], count),
              "profile %zu returned the wrong content for entry %zu", n, i);
        arcforge_member_free(member);
      }
    }
    arcforge_folder_free(tree);
  }
  arcforge_reads_free(reads);
  arcforge_archive_free(archive);
}

static void check_escape(arcforge_job *job) {
  static const char *names[] = {"ok.txt", "../escape.txt"};
  static const char *texts[] = {"fine", "outside"};
  CHECK(write_pair(at("escape.zip"), names, texts), "cannot write escape.zip");
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("escape.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "list an archive with an escaping entry");
  if (archive == NULL) {
    return;
  }
  CHECK(arcforge_archive_entry_count(archive) == 2, "escape.zip lists %zu",
        arcforge_archive_entry_count(archive));
  expect(job,
         arcforge_archive_extract(job, archive, at("escape-out"), NULL, NULL),
         ARCFORGE_STATUS_UNSAFE_PATH, "refuse an entry that leaves the folder");
  CHECK(!exists(at("escape.txt")), "escape.txt was written outside");
  CHECK(!exists(at("escape-out/ok.txt")), "a refused extraction wrote ok.txt");
  arcforge_folder *tree = NULL;
  expect(job, arcforge_archive_folder(job, archive,
                                     ARCFORGE_FOLDER_PLATFORM_LINUX, &tree),
         ARCFORGE_STATUS_OK, "index only visible members");
  arcforge_reads *reads = NULL;
  expect(job, arcforge_archive_reads(job, archive, &reads), ARCFORGE_STATUS_OK,
         "check metadata once for direct reads");
  arcforge_archive_free(archive);
  if (reads)
    check_reads(job, reads);
  if (tree != NULL) {
    arcforge_folder_omission reason;
    CHECK(arcforge_folder_omission_count(tree) == 1 &&
              arcforge_folder_omission_at(tree, 0, &reason) ==
                  ARCFORGE_STATUS_OK &&
              reason.entry_id == 1 &&
              reason.reason == ARCFORGE_OMISSION_UNSAFE_PATH,
          "exact reason for the omitted path");
    CHECK(arcforge_folder_omission_at(tree, 1, &reason) ==
              ARCFORGE_STATUS_INVALID_ARGUMENT &&
              !arcforge_folder_for_entry(tree, 1) &&
              !arcforge_folder_lookup(tree, ARCFORGE_FOLDER_ROOT, "OK.TXT"),
          "invalid index and case-sensitive lookup");
    arcforge_folder_item item;
    CHECK(arcforge_folder_get(tree, arcforge_folder_for_entry(tree, 0), &item) ==
              ARCFORGE_STATUS_OK &&
              item.name_length == 6 && memcmp(item.name, "ok.txt", 6) == 0,
          "the folder owns its names after freeing the archive");
    arcforge_folder_free(tree);
  }
}

static void check_edits(arcforge_job *job) {
  size_t original_size = 0;
  unsigned char *original = read_file(at("sample.zip"), &original_size);
  CHECK(original != NULL, "cannot read sample.zip");
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("sample.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "open sample.zip for edits");
  arcforge_entry readme, data;
  if (archive == NULL || original == NULL ||
      !find_entry(archive, "input/readme.txt", &readme) ||
      !find_entry(archive, "input/docs/data.bin", &data)) {
    failures++;
    free(original);
    arcforge_archive_free(archive);
    return;
  }
  size_t before = arcforge_archive_entry_count(archive);

  arcforge_save_result saved;
  memset(&saved, 0, sizeof saved);
  expect(job,
         arcforge_archive_delete(job, archive, &readme.id, 1,
                                 at("without-readme.zip"), &saved),
         ARCFORGE_STATUS_OK, "delete an entry into a new file");
  CHECK(saved.entries_removed == 1, "removed %llu entries",
        (unsigned long long)saved.entries_removed);
  arcforge_archive *copy = NULL;
  expect(job, arcforge_archive_open(job, at("without-readme.zip"), NULL, &copy),
         ARCFORGE_STATUS_OK, "open the copy");
  CHECK(copy != NULL && arcforge_archive_entry_count(copy) == before - 1,
        "the copy lists the wrong entries");
  arcforge_archive_free(copy);

  uint64_t unknown = 999999;
  expect(job,
         arcforge_archive_delete(job, archive, &unknown, 1, at("x.zip"), NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse an unknown entry");
  expect(job, arcforge_archive_delete(job, archive, NULL, 0, at("x.zip"), NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "refuse an empty selection");

  expect(job,
         arcforge_archive_rename(job, archive, data.id, "renamed.bin",
                                 at("sample.7z"), NULL),
         ARCFORGE_STATUS_DESTINATION_EXISTS, "refuse to save over a file");
  CHECK(same_file(original, original_size, at("sample.zip")),
        "a refused save changed the source");

  arcforge_job *canceled = arcforge_job_new();
  arcforge_job_cancel(canceled);
  expect(canceled,
         arcforge_archive_delete(canceled, archive, &readme.id, 1, NULL, NULL),
         ARCFORGE_STATUS_CANCELED, "cancel a save over the source");
  arcforge_job_free(canceled);
  CHECK(same_file(original, original_size, at("sample.zip")),
        "a canceled save changed the source");

  memset(&saved, 0, sizeof saved);
  expect(job,
         arcforge_archive_rename(job, archive, data.id, "renamed.bin",
                                 at("renamed.zip"), &saved),
         ARCFORGE_STATUS_OK, "rename an entry into a new file");
  CHECK(saved.entries_renamed == 1, "renamed %llu entries",
        (unsigned long long)saved.entries_renamed);
  copy = NULL;
  expect(job, arcforge_archive_open(job, at("renamed.zip"), NULL, &copy),
         ARCFORGE_STATUS_OK, "open the renamed copy");
  arcforge_entry renamed;
  CHECK(copy != NULL && find_entry(copy, "input/docs/renamed.bin", &renamed),
        "the copy has no input/docs/renamed.bin");
  arcforge_archive_free(copy);
  CHECK(same_file(original, original_size, at("sample.zip")),
        "saving a copy changed the source");
  arcforge_archive_free(archive);
  free(original);
}

static void check_passwords(arcforge_job *job) {
  char input[4096];
  snprintf(input, sizeof input, "%s", at("input/readme.txt"));
  const char *inputs[1] = {input};
  arcforge_create_options options;
  memset(&options, 0, sizeof options);
  options.format = ARCFORGE_FORMAT_ZIP;
  options.level = -1;
  options.password = "correct horse";
  expect(job, arcforge_create(job, inputs, 1, at("secret.zip"), &options, NULL),
         ARCFORGE_STATUS_OK, "create an encrypted ZIP");
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("secret.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "list an encrypted ZIP without its password");
  if (archive != NULL) {
    arcforge_entry entry;
    CHECK(arcforge_archive_entry(archive, 0, &entry) == ARCFORGE_STATUS_OK &&
              (entry.flags & ARCFORGE_ENTRY_ENCRYPTED),
          "the entry is not marked encrypted");
    expect(job,
           arcforge_archive_extract(job, archive, at("secret-out"), NULL, NULL),
           ARCFORGE_STATUS_PASSWORD_REQUIRED, "extraction needs the password");
    arcforge_archive_free(archive);
  }
  archive = NULL;
  expect(job, arcforge_archive_open(job, at("secret.zip"), "wrong", &archive),
         ARCFORGE_STATUS_WRONG_PASSWORD, "refuse a wrong password");
  CHECK(archive == NULL, "a failed open returned a handle");
  expect(job,
         arcforge_archive_open(job, at("secret.zip"), "correct horse", &archive),
         ARCFORGE_STATUS_OK, "open with the password");
  if (archive != NULL) {
    expect(job,
           arcforge_archive_extract(job, archive, at("secret-out"), NULL, NULL),
           ARCFORGE_STATUS_OK, "extract with the password");
    arcforge_archive_free(archive);
  }
}

static void check_errors(arcforge_job *job) {
  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("missing.zip"), NULL, &archive),
         ARCFORGE_STATUS_IO, "a missing file");
  const char *message = arcforge_job_message(job);
  CHECK(message != NULL && message[0] != '\0', "no message after a failure");
  const char *text = "just text, not an archive";
  CHECK(write_file(at("plain.txt"), (const unsigned char *)text, strlen(text)),
        "cannot write plain.txt");
  expect(job, arcforge_archive_open(job, at("plain.txt"), NULL, &archive),
         ARCFORGE_STATUS_UNSUPPORTED, "a file that is not an archive");
  expect(job, arcforge_archive_open(job, NULL, NULL, &archive),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "a NULL path");
  message = arcforge_job_message(job);
  CHECK(message != NULL && strstr(message, "path") != NULL,
        "the message does not name the path: %s", message);
  expect(job, arcforge_archive_open(job, "\xff\xfe.zip", NULL, &archive),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "a path that is not UTF-8");
  expect(job, arcforge_archive_open(job, at("sample.zip"), NULL, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "a NULL output");
  expect(NULL, arcforge_archive_open(NULL, at("sample.zip"), NULL, &archive),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "a NULL job");
  CHECK(archive == NULL, "a failed open returned a handle");
  expect(job, arcforge_archive_test(job, NULL, NULL),
         ARCFORGE_STATUS_INVALID_ARGUMENT, "a NULL archive");
  CHECK(arcforge_archive_entry_count(NULL) == 0, "entries of NULL");
  CHECK(arcforge_archive_format(NULL) == NULL, "format of NULL");
  CHECK(arcforge_job_message(NULL) == NULL, "message of NULL");

  expect(job, arcforge_archive_open(job, at("sample.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "a success after failures");
  message = arcforge_job_message(job);
  CHECK(message != NULL && message[0] == '\0',
        "a success left the message %s", message);
  arcforge_archive_free(archive);

  arcforge_job_free(NULL);
  arcforge_archive_free(NULL);
  arcforge_string_free(NULL);
  arcforge_job_cancel(NULL);
}

static void check_capabilities(arcforge_job *job, const char *output) {
  arcforge_string *report = NULL;
  expect(job, arcforge_capabilities(job, &report), ARCFORGE_STATUS_OK,
         "read the capability report");
  if (report == NULL) {
    return;
  }
  const char *json = arcforge_string_data(report);
  size_t length = arcforge_string_length(report);
  CHECK(json != NULL && strlen(json) == length && length > 2 && json[0] == '{',
        "the report is not a JSON object");
  CHECK(strstr(json, "\"zip\"") != NULL, "the report does not name ZIP");
  if (output != NULL) {
    CHECK(write_file(output, (const unsigned char *)json, length),
          "cannot write %s", output);
  }
  arcforge_string_free(report);
}

int main(int argc, char **argv) {
  if (argc < 2 || argc > 3) {
    fprintf(stderr, "usage: %s WORK_DIR [CAPABILITIES_JSON]\n", argv[0]);
    return 2;
  }
  work = argv[1];

  arcforge_job *job = arcforge_job_new();
  if (job == NULL) {
    fprintf(stderr, "FAIL arcforge_job_new returned NULL\n");
    return 1;
  }
  check_version();
  write_inputs();
  check_create(job);
  check_listing(job, "sample.zip", "zip");
  check_listing(job, "sample.7z", "7z");
  check_listing(job, "sample.tar.gz", "tar-pax");

  arcforge_archive *archive = NULL;
  expect(job, arcforge_archive_open(job, at("sample.zip"), NULL, &archive),
         ARCFORGE_STATUS_OK, "open sample.zip");
  if (archive != NULL) {
    check_extraction(job, archive);
    check_limits(archive);
    check_cancellation(archive);
    arcforge_archive_free(archive);
  }
  check_folder_names(job);
  check_escape(job);
  check_edits(job);
  check_passwords(job);
  check_errors(job);
  check_capabilities(job, argc == 3 ? argv[2] : NULL);
  arcforge_job_free(job);

  if (failures != 0) {
    fprintf(stderr, "%d check(s) failed\n", failures);
    return 1;
  }
  printf("all checks passed\n");
  return 0;
}
