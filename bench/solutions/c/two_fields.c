#include <stddef.h>
#include <stdint.h>

uint64_t two_fields(uint8_t *a, uint8_t *b, const uint8_t *msg, uint64_t n)
{
    if (n < 2 || msg[0] > n - 2)
        return UINT64_MAX;
    uint64_t x = msg[0], y = msg[x + 1];
    if (x + y + 2 != n)
        return UINT64_MAX;
    for (uint64_t i = 0; i < x; i++)
        a[i] = msg[1 + i];
    for (uint64_t i = 0; i < y; i++)
        b[i] = msg[x + 2 + i];
    return x + 256 * y;
}
