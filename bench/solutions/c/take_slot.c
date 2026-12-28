#include <stddef.h>
#include <stdint.h>

uint64_t take_slot(uint8_t *used, uint64_t n)
{
    for (uint64_t i = 0; i < n; i++)
        if (used[i] == 0) {
            used[i] = 1;
            return i;
        }
    return UINT64_MAX;
}
