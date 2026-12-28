#include <stddef.h>
#include <stdint.h>

uint64_t three_fields(uint8_t *a, uint8_t *b, uint8_t *c, const uint8_t *msg, uint64_t n)
{
    uint8_t *to[3] = {a, b, c};
    uint64_t at = 0, r = 0;
    for (int f = 0; f < 3; f++) {
        if (at >= n || msg[at] > n - at - 1)
            return UINT64_MAX;
        r |= (uint64_t)msg[at] << 8 * f;
        at += 1 + (uint64_t)msg[at];
    }
    if (at != n)
        return UINT64_MAX;
    at = 0;
    for (int f = 0; f < 3; f++) {
        for (uint64_t i = 0; i < msg[at]; i++)
            to[f][i] = msg[at + 1 + i];
        at += 1 + (uint64_t)msg[at];
    }
    return r;
}
