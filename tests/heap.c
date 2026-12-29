/* Uses the proven allocator as a C program would, and checks every piece against a plain record. */
#include "heap.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x) do { if (!(x)) { printf("line %d: %s\n", __LINE__, #x); exit(1); } } while (0)

static uint32_t seed = 1;
static uint32_t rnd(void) { return seed = seed * 1103515245 + 12345, seed >> 8; }

enum { M = 211, CAP = 16 * M + 5, MOST = 60 };
static _Alignas(16) uint8_t heap[CAP];
static uint8_t map[M];

/* The first place with room for k units, looked for in the simplest way, or -1. */
static int first(int k) {
    for (int b = 0; b + k <= M; b++) {
        int j = 0;
        while (j < k && !map[b + j]) j++;
        if (j == k) return b;
    }
    return -1;
}

int main(void) {
    struct { uint8_t *p; int n, id; } live[MOST];
    int count = 0, refused = 0;
    for (int step = 0; step < 300000; step++) {
        if (count < MOST && rnd() % 100 < (step / 1000 % 2 ? 60 : 45)) {
            int n = rnd() % (rnd() % 8 ? 100 : 1500), k = n ? (n + 15) / 16 : 1;
            int want = first(k);
            uint8_t *p = heap_alloc(map, M, heap, CAP, n);
            CHECK(p == (want < 0 ? NULL : heap + 16 * want));
            if (!p) { refused++; continue; }
            memset(p, step, n);
            live[count].p = p, live[count].n = n, live[count++].id = step;
        } else if (count) {
            int i = rnd() % count, n = live[i].n;
            uint8_t *p = live[i].p;
            for (int j = 0; j < n; j++) CHECK(p[j] == (uint8_t)live[i].id);
            CHECK(!heap_free(map, M, heap, CAP, p + 1 + rnd() % 15));
            if (n > 16) CHECK(!heap_free(map, M, heap, CAP, p + 16));
            CHECK(heap_free(map, M, heap, CAP, p) == (uint64_t)(n ? (n + 15) / 16 : 1));
            CHECK(!heap_free(map, M, heap, CAP, p));
            live[i] = live[--count];
        }
    }
    CHECK(refused > 1000);
    while (count) CHECK(heap_free(map, M, heap, CAP, live[--count].p));
    /* All is one piece again. */
    for (int j = 0; j < M; j++) CHECK(!map[j]);
    CHECK(!heap_alloc(map, M, heap, CAP, 16 * M + 1));
    CHECK(!heap_alloc(map, M, heap, CAP, UINT64_MAX));
    CHECK(!heap_alloc(map, 0, heap, CAP, 1));
    CHECK(!heap_free(map, M, heap, CAP, NULL));
    CHECK(!heap_free(map, M, heap, CAP, heap + CAP - 1));
    CHECK(heap_alloc(map, M, heap, CAP, 16 * M) == heap);
    CHECK(heap_free(map, M, heap, CAP, heap) == M);
    puts("all right");
}
