#include <stddef.h>
#include <stdint.h>

void split_rgb(uint8_t *r, uint8_t *g, uint8_t *b, const uint8_t *src, uint64_t n, uint64_t m)
{
    (void)m;
    for (uint64_t i = 0; i < n; i++) {
        r[i] = src[3 * i];
        g[i] = src[3 * i + 1];
        b[i] = src[3 * i + 2];
    }
}
