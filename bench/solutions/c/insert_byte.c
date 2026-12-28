#include <stddef.h>
#include <stdint.h>

uint64_t insert_byte(uint8_t *buf, uint64_t cap, uint64_t len, uint64_t pos, uint8_t v)
{
    if (len >= cap || pos > len)
        return UINT64_MAX;
    for (uint64_t i = len; i > pos; i--)
        buf[i] = buf[i - 1];
    buf[pos] = v;
    return len + 1;
}
