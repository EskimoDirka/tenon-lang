#include <stddef.h>
#include <stdint.h>

uint64_t find_header_end(const uint8_t *buf, uint64_t n)
{
    for (uint64_t i = 3; i < n; i++)
        if (buf[i - 3] == 13 && buf[i - 2] == 10 && buf[i - 1] == 13 && buf[i] == 10)
            return i + 1;
    return UINT64_MAX;
}
