#include <stddef.h>
#include <stdint.h>

uint64_t reduce_once(uint64_t *r, const uint64_t *a, const uint64_t *m)
{
    uint64_t t = a[1] > m[1] || (a[1] == m[1] && a[0] >= m[0]);
    r[0] = a[0];
    r[1] = a[1];
    if (t) {
        r[0] = a[0] - m[0];
        r[1] = a[1] - m[1] - (a[0] < m[0]);
    }
    return t;
}
