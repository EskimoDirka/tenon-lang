#include <stddef.h>
#include <stdint.h>

uint64_t add192(uint64_t *r, const uint64_t *a, const uint64_t *b)
{
    uint64_t c = 0;
    for (int i = 0; i < 3; i++) {
        uint64_t s = a[i] + b[i], t = s + c;
        c = (s < a[i]) | (t < s);
        r[i] = t;
    }
    return c;
}
