/* Calls the three routines of milestone 5 and compares each result with the one
   that other code gets another way: strtoull, long arithmetic on bits, and a
   checksum that works from the other end of each byte. */
#include "crc32.h"
#include "mod_add256.h"
#include "parse_u64.h"
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CHECK(x) do { if (!(x)) { printf("line %d: %s\n", __LINE__, #x); return 1; } } while (0)

static uint64_t seed = 1;
static uint64_t next(void) {
  uint64_t z = seed += 0x9e3779b97f4a7c15;
  z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9;
  z = (z ^ (z >> 27)) * 0x94d049bb133111eb;
  return z ^ (z >> 31);
}

/* Highest bit first, with the polynomial as the standard writes it. */
static uint32_t flip(uint32_t x, int bits) {
  uint32_t r = 0;
  for (int i = 0; i < bits; i++) r |= (x >> i & 1) << (bits - 1 - i);
  return r;
}
static uint32_t crc(const uint8_t *d, size_t n) {
  uint32_t c = 0xffffffff;
  for (size_t i = 0; i < n; i++) {
    c ^= flip(d[i], 8) << 24;
    for (int k = 0; k < 8; k++) c = c >> 31 ? c << 1 ^ 0x04c11db7 : c << 1;
  }
  return ~flip(c, 32);
}

static int bit(const uint64_t *x, int i) { return x[i / 64] >> (i % 64) & 1; }
static int less(const uint64_t *a, const uint64_t *b) {
  for (int i = 255; i >= 0; i--)
    if (bit(a, i) != bit(b, i)) return bit(b, i);
  return 0;
}
/* Is a + b == r + (k ? m : 0)? Bit by bit from the lowest, with both carries. */
static int same(const uint64_t *a, const uint64_t *b, const uint64_t *r, const uint64_t *m, int k) {
  int c = 0, d = 0;
  for (int i = 0; i < 256; i++) {
    c += bit(a, i) + bit(b, i);
    d += bit(r, i) + (k && bit(m, i));
    if ((c ^ d) & 1) return 0;
    c >>= 1, d >>= 1;
  }
  return c == d;
}

int main(void) {
  static uint8_t buf[600];
  CHECK(crc32((const uint8_t *)"123456789", 9) == 0xcbf43926);
  for (int t = 0; t < 2000; t++) {
    size_t n = next() % sizeof buf;
    for (size_t i = 0; i < n; i++) buf[i] = next();
    CHECK(crc32(buf, n) == crc(buf, n));
  }

  int done[2] = {0, 0};
  for (int t = 0; t < 100000; t++) {
    uint64_t a[4], b[4], m[4], r[4];
    for (int i = 0; i < 4; i++) {
      /* Limbs that are all ones or zero make long carries. */
      uint64_t k = next();
      m[i] = k & 1 ? next() : UINT64_MAX;
      a[i] = k & 2 ? next() : k & 4 ? m[i] : 0;
      b[i] = k & 8 ? next() : k & 16 ? m[i] : 0;
    }
    if (!less(a, m) || !less(b, m)) continue;
    uint64_t was[12];
    memcpy(was, a, 32), memcpy(was + 4, b, 32), memcpy(was + 8, m, 32);
    mod_add256(r, a, b, m);
    int over = same(a, b, r, m, 1);
    CHECK(less(r, m) && (over || same(a, b, r, m, 0)));
    done[over]++;
    CHECK(!memcmp(was, a, 32) && !memcmp(was + 4, b, 32) && !memcmp(was + 8, m, 32));
  }

  CHECK(done[0] > 1000 && done[1] > 1000);

  const char *fixed[] = {"", "0", "007", "x", "12x3", "18446744073709551615", "18446744073709551616", "18446744073709551609x",
                         "18446744073709551620", "00018446744073709551615", "99999999999999999999", "/", ":", "1:", "1/"};
  for (int t = 0; t < 20000; t++) {
    char s[40];
    size_t n;
    if (t < (int)(sizeof fixed / sizeof *fixed)) {
      n = strlen(strcpy(s, fixed[t]));
    } else {
      n = next() % 26;
      for (size_t i = 0; i < n; i++) s[i] = (char)(next() % 40 ? '0' + next() % 10 : next());
    }
    size_t k = 0;
    while (k < n && s[k] >= '0' && s[k] <= '9') k++;
    /* The longest run of digits that fits, by the C library. */
    uint64_t want = 0;
    for (; k > 0; k--) {
      char p[40] = {0};
      memcpy(p, s, k);
      errno = 0;
      want = strtoull(p, NULL, 10);
      if (!errno) break;
      want = 0;
    }
    uint64_t got = 7;
    CHECK(parse_u64((const uint8_t *)s, n, &got) == k && got == want);
  }
  puts("all right");
  return 0;
}
