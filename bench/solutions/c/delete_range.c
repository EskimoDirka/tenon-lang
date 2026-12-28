#include <stddef.h>
#include <stdint.h>

uint64_t delete_range(uint8_t *buf, uint64_t cap, uint64_t len, uint64_t pos, uint64_t k)
{
    if (len > cap || pos > len || k > len - pos)
        return UINT64_MAX;
    for (uint64_t i = pos; i < len - k; i++)
        buf[i] = buf[i + k];
    for (uint64_t i = len - k; i < len; i++)
        buf[i] = 0;
    return len - k;
}
