#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) { printf("sandbox %s\n", getenv("APP_SANDBOX_CONTAINER_ID") ? getenv("APP_SANDBOX_CONTAINER_ID") : "none"); fflush(stdout); return system(argv[1]) >> 8; }
