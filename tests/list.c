/* A list from `programs/list.tn` beside a plain array that holds the same nodes in the same order. */
#include "list.h"
#include <stdio.h>
#include <string.h>
#ifdef GHOST
/* The same blocks with the ranks as a ghost: C does not pass them. */
#define RANKS
#else
#define RANKS rank,
#endif
#define N 12
int main(void) {
    uint64_t next[N], key[N], head = UINT64_MAX, seed = 1;
    uint64_t plain[N];
#ifndef GHOST
    uint64_t rank[N] = {0};
#endif
    unsigned len = 0;
    for (unsigned i = 0; i < N; i++) next[i] = 7, key[i] = i * 5 % N;
    for (unsigned step = 0; step < 200000; step++) {
        seed = seed * 6364136223846793005u + 1442695040888963407u;
        uint64_t r = seed >> 33, x = 0;
        for (unsigned i = 0; i < len; i++) if (plain[i] == x) x++, i = -1;
        unsigned a = len ? r / 4 % len : 0;
        if (r % 4 == 0 && x < N) {
            list_push(next, RANKS N, head, x);
            memmove(plain + 1, plain, len++ * sizeof *plain);
            plain[0] = head = x;
        } else if (r % 4 == 1 && x < N && len) {
            list_insert_after(next, RANKS N, head, plain[a], x);
            memmove(plain + a + 2, plain + a + 1, (len++ - a - 1) * sizeof *plain);
            plain[a + 1] = x;
        } else if (r % 4 == 2 && len) {
            uint64_t b = list_remove_after(next, RANKS N, head, plain[a]);
            if (b != (a + 1 < len ? plain[a + 1] : UINT64_MAX)) return printf("removed %u: step %u\n", (unsigned)b, step);
            if (a + 1 < len) memmove(plain + a + 1, plain + a + 2, (--len - a - 1) * sizeof *plain);
        }
        uint64_t want = r / 64 % N, there = 0, at = head;
        for (unsigned i = 0; i < len; i++) {
            if (at != plain[i]) return printf("node %u: step %u\n", i, step);
            at = next[at];
            there |= key[plain[i]] == want;
        }
        if (at != UINT64_MAX || list_has(next, RANKS N, head, key, want) != there) return printf("search: step %u\n", step);
    }
    puts("all right");
}
