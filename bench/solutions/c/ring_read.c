#include <stddef.h>
#include <stdint.h>

uint64_t ring_read(uint8_t *dst, uint64_t k, const uint8_t *buf, uint64_t cap, uint64_t *q)
{
    uint64_t at = q[0], t = q[1] < k ? q[1] : k;
    if (at >= cap || q[1] > cap)
        return UINT64_MAX;
    for (uint64_t i = 0; i < t; i++) {
        dst[i] = buf[at];
        at = at + 1 == cap ? 0 : at + 1;
    }
    q[0] = at;
    q[1] -= t;
    return t;
}
