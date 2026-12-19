#include "shared.h"

/* Synthetic input for the PDB fixture. Nothing runs it. */
int scale(int value) { return value * SHARED_FACTOR; }
int entry(void) { return scale(6) + helper(1); }
