#include <stddef.h>
#include <stdint.h>

uint64_t parse_u16(const uint8_t *s, uint64_t n)
{
    if (n == 0 || n > 5)
        return UINT64_MAX;
    uint64_t v = 0;
    for (uint64_t i = 0; i < n; i++) {
        if (s[i] < 48 || s[i] > 57)
            return UINT64_MAX;
        v = 10 * v + s[i] - 48;
    }
    return v <= 65535 ? v : UINT64_MAX;
}
