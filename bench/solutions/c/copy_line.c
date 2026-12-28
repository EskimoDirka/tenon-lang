#include <stddef.h>
#include <stdint.h>

uint64_t copy_line(uint8_t *dst, const uint8_t *src, uint64_t n)
{
    uint64_t r = n;
    while (r > 0 && (src[r - 1] == ' ' || src[r - 1] == '\t'))
        r--;
    for (uint64_t i = 0; i < n; i++)
        dst[i] = i < r ? src[i] : 0;
    return r;
}
