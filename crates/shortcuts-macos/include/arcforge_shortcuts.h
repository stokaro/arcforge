/*
 * The C functions of ArcForge's Shortcuts extension (crates/shortcuts-macos,
 * src/abi.rs). Only the extension's Swift code uses them; they are not a
 * public library.
 *
 * A job runs one request: a JSON document that names an operation
 * ("create", "extract" or "test") and its values. arcforge_shortcuts_job_run
 * does the work on the calling thread and returns the outcome as JSON. While
 * it runs, other threads may read the job's progress, cancel it, or pass it
 * samples of their base priority, from which it notices a cancel in
 * Shortcuts. Free each returned string with arcforge_shortcuts_string_free,
 * and the job with arcforge_shortcuts_job_free once no call uses it.
 */
#ifndef ARCFORGE_SHORTCUTS_H
#define ARCFORGE_SHORTCUTS_H

#include <stdint.h>

typedef struct ArcforgeShortcutsJob ArcforgeShortcutsJob;

/* "arcforge-build-variant=<name>;", a static string. */
const char *arcforge_shortcuts_variant(void);

ArcforgeShortcutsJob *arcforge_shortcuts_job_new(void);
void arcforge_shortcuts_job_free(ArcforgeShortcutsJob *job);

/* The outcome as JSON; never NULL. */
char *arcforge_shortcuts_job_run(const ArcforgeShortcutsJob *job, const char *request);

void arcforge_shortcuts_job_cancel(const ArcforgeShortcutsJob *job);

/* Thousandths of the work done, or -1 while that is not known. */
int32_t arcforge_shortcuts_job_progress(const ArcforgeShortcutsJob *job);

/* 1 once the job counts as canceled in Shortcuts, which cancels it. */
int32_t arcforge_shortcuts_job_priority(const ArcforgeShortcutsJob *job, int32_t priority, uint64_t milliseconds);

/* The formats Create Archive offers, as JSON: [{"value": "zip",
 * "title": "ZIP"}, ...]. Free it with arcforge_shortcuts_string_free. */
char *arcforge_shortcuts_formats(void);

void arcforge_shortcuts_string_free(char *text);

#endif
