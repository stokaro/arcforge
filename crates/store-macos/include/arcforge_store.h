// What the Swift and the Rust part of the store call from each other.
// src/abi.rs has the other side.

#ifndef ARCFORGE_STORE_H
#define ARCFORGE_STORE_H

#include <stdbool.h>
#include <stdint.h>

// The levels, as numbers: 0 free, 1 Pro, 2 Ultimate.
struct arcforge_store_state {
    // What the user has now, with a running trial.
    int32_t level;
    // What was bought.
    int32_t owned;
    // The trial: 0 is over or unknown, 1 can start, 2 runs.
    int32_t trial;
    // When a running trial ends, in milliseconds since 1970.
    int64_t trial_until;
};

// Defined in Rust. `facts` is JSON that is read during the call; see `Facts` in
// src/lib.rs. Any thread may call it.
void arcforge_store_changed(const char *facts, struct arcforge_store_state *state);

// The button that the window leads to: -1 none, 0 the trial, 1 Pro, 2 Ultimate.
// `wanted` is the level of a file, or -1.
int32_t arcforge_store_lead(int32_t level, bool trial_can_start, int32_t wanted);

#endif
