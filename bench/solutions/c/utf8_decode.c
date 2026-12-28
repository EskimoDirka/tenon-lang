#include <stddef.h>
#include <stdint.h>

uint64_t utf8_decode(const uint8_t *buf, uint64_t n)
{
    if (n == 0)
        return UINT64_MAX;
    uint64_t c = buf[0], size, least;
    if (c < 0x80)
        return 1 << 24 | c;
    if (c >= 0xC2 && c <= 0xDF)
        size = 2, c &= 0x1F, least = 0x80;
    else if (c >= 0xE0 && c <= 0xEF)
        size = 3, c &= 0x0F, least = 0x800;
    else if (c >= 0xF0 && c <= 0xF4)
        size = 4, c &= 0x07, least = 0x10000;
    else
        return UINT64_MAX;
    if (n < size)
        return UINT64_MAX;
    for (uint64_t i = 1; i < size; i++) {
        if (buf[i] >> 6 != 2)
            return UINT64_MAX;
        c = c << 6 | (buf[i] & 0x3F);
    }
    if (c < least || c > 0x10FFFF || (c >= 0xD800 && c <= 0xDFFF))
        return UINT64_MAX;
    return size << 24 | c;
}
