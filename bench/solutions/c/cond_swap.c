#include <stddef.h>
#include <stdint.h>

void cond_swap(uint64_t *a, uint64_t *b, uint64_t n, uint64_t bit)
{
    uint64_t mask = 0 - bit;
    for (uint64_t i = 0; i < n; i++) {
        uint64_t d = (a[i] ^ b[i]) & mask;
        a[i] ^= d;
        b[i] ^= d;
    }
}
