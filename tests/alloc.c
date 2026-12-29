/* Uses the proven allocators as a C program would, and checks every piece against a plain record. */
#include "alloc.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x) do { if (!(x)) { printf("line %d: %s\n", __LINE__, #x); exit(1); } } while (0)

static uint32_t seed = 1;
static uint32_t rnd(void) { return seed = seed * 1103515245 + 12345, seed >> 8; }

static void arena(void) {
    enum { CAP = 1000 };
    static _Alignas(16) uint8_t heap[CAP];
    for (int round = 0; round < 2000; round++) {
        uint64_t used = 0, sizes[CAP];
        uint8_t *at[CAP];
        int count = 0;
        for (;;) {
            uint64_t n = 1 + rnd() % 90;
            uint8_t *p = arena_alloc(&used, heap, CAP, n);
            if (!p) {
                /* Refused only if it does not fit behind the next multiple of 16. */
                CHECK((used + 15) / 16 * 16 + n > CAP);
                break;
            }
            CHECK((uintptr_t)p % 16 == 0 && p >= heap && p + n <= heap + CAP);
            memset(p, count, n);
            at[count] = p, sizes[count++] = n;
        }
        for (int i = 0; i < count; i++)
            for (uint64_t k = 0; k < sizes[i]; k++) CHECK(at[i][k] == (uint8_t)i);
        CHECK(!arena_alloc(&used, heap, CAP, 0));
        CHECK(!arena_alloc(&used, heap, CAP, UINT64_MAX));
        used = UINT64_MAX;
        CHECK(!arena_alloc(&used, heap, CAP, 1) && used == UINT64_MAX);
    }
}

static void pool(void) {
    enum { N = 37, CELLS = 8 * N };
    static uint64_t heap[CELLS], link[N], head;
    uint64_t *live[N];
    int count = 0;
    pool_init(&head, link, N);
    for (int step = 0; step < 200000; step++) {
        if (rnd() % 100 < (step / 1000 % 2 ? 60 : 40)) {
            uint64_t *p = pool_alloc(&head, link, N, heap, CELLS);
            CHECK(!p == (count == N));
            if (p) {
                for (int k = 0; k < 8; k++) p[k] = (uintptr_t)p + k;
                live[count++] = p;
            }
        } else if (count) {
            int i = rnd() % count;
            uint64_t *p = live[i];
            for (int k = 0; k < 8; k++) CHECK(p[k] == (uintptr_t)p + k);
            CHECK(!pool_free(&head, link, N, heap, CELLS, p + 1 + rnd() % 7));
            CHECK(pool_free(&head, link, N, heap, CELLS, p) == 1);
            CHECK(!pool_free(&head, link, N, heap, CELLS, p));
            live[i] = live[--count];
        }
    }
    CHECK(!pool_free(&head, link, N, heap, CELLS, NULL));
}

int main(void) {
    arena();
    pool();
    puts("all right");
}
