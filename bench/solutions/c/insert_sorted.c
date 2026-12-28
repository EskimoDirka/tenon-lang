#include <stddef.h>
#include <stdint.h>

uint64_t insert_sorted(uint8_t *a, uint64_t cap, uint64_t len, uint8_t v)
{
    if (len == cap)
        return UINT64_MAX;
    uint64_t i = len;
    for (; i > 0 && a[i - 1] > v; i--)
        a[i] = a[i - 1];
    a[i] = v;
    return i;
}
