/* Calls the library of fast routines and compares it with plain loops and with the C library.
   Each buffer ends or starts right beside a page that may not be touched. With AVX2 defined
   it calls the versions with 32-byte registers, which exist for four routines. */
#define _DEFAULT_SOURCE
#ifdef AVX2
#include "bytes_avx2.h"
#define copy_bytes copy_bytes_avx2
#define fill_bytes fill_bytes_avx2
#define find_byte find_byte_avx2
#define find_difference find_difference_avx2
#else
#include "bytes.h"
#endif
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#define CHECK(x) do { if (!(x)) { printf("line %d: %s (n = %zu, at = %zu)\n", __LINE__, #x, n, at); return 1; } } while (0)

/* A page to use between two pages that stop the program. */
static uint8_t *page(size_t size) {
  uint8_t *p = mmap(0, 3 * size, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (p == MAP_FAILED || mprotect(p + size, size, PROT_READ | PROT_WRITE)) return 0;
  return p + size;
}
static uint8_t byte(size_t i) { return i * 7 % 251; }

int main(void) {
  size_t size = sysconf(_SC_PAGESIZE), n = 0, at = 0;
  uint8_t *a = page(size), *b = page(size);
  CHECK(a && b);
#ifdef AVX2
  if (!__builtin_cpu_supports("avx2")) return puts("no AVX2"), 0;
#endif
  /* From 1024 or 1536 on, copies and fills take another path. */
  for (n = 0; n <= 4078; n += n == 300 ? 205 : n == 520 ? 496 : n == 1032 ? 496 : n == 1540 ? 2530 : 1)
    for (size_t k = 0; k < 18; k++) {
      /* Up to 8 bytes from the start of the page, or from its end. */
      at = k < 9 ? k : size - n - (k - 9);
      size_t bt = k < 9 ? (k * 5) % 9 : size - n - (k * 5) % 9;
      uint8_t *d = a + at, *s = b + bt;
      for (size_t i = 0; i < size; i++) b[i] = byte(i);
      memset(a, 0xee, size);
      copy_bytes(d, s, n);
      CHECK(!memcmp(d, s, n));
      for (size_t i = 0; i < size; i++) CHECK((i >= at && i < at + n) || a[i] == 0xee);
      for (size_t i = 0; i < size; i++) CHECK(b[i] == byte(i));

      CHECK(find_difference(d, s, n) == n);
      CHECK(find_byte(d, n, 0xff) == n);
      for (size_t i = 0; i < n; i += 1 + i / 40) {
        uint8_t was = d[i];
        d[i] = 0xff;
        if (i + 3 < n) d[i + 3] = 0xff;
        CHECK(find_byte(d, n, 0xff) == i && find_difference(d, s, n) == i);
        d[i] = was;
        if (i + 3 < n) d[i + 3] = s[i + 3];
      }

#ifndef AVX2
      /* A line end at each place, a second one later, and halves of one before it.
         A half also stands right after the end, where it must not be seen. */
      CHECK(find_crlf(d, n) == SIZE_MAX);
      for (size_t i = 0; i + 1 < n; i += 1 + i / 40) {
        memcpy(d, s, n);
        if (i > 2) d[i - 3] = 13, d[i - 2] = 11, d[i - 1] = 10;
        d[i] = 13, d[i + 1] = 10;
        if (i + 4 < n) d[i + 3] = 13, d[i + 4] = 10;
        CHECK(find_crlf(d, n) == i);
        CHECK(find_crlf(d, i + 1) == SIZE_MAX);
      }

      /* Turned round once, and back. */
      memcpy(d, s, n);
      reverse_bytes(d, n);
      for (size_t i = 0; i < n; i++) CHECK(d[i] == s[n - 1 - i]);
      reverse_bytes(d, n);
      CHECK(!memcmp(d, s, n));

      /* One byte put in at each place, into a full buffer less one and with room to spare. */
      for (size_t room = 1; room < 5 && room <= n; room += 3)
        for (size_t len = n - room, i = 0; i <= len; i += 1 + i / 40) {
          memcpy(d, s, n);
          CHECK(insert_byte(d, n, len, i, 0xfe) == len + 1);
          for (size_t j = 0; j < n; j++) CHECK(d[j] == (j == i ? 0xfe : s[j > i && j <= len ? j - 1 : j]));
        }
      memcpy(d, s, n);
      CHECK(insert_byte(d, n, n, 0, 1) == SIZE_MAX && insert_byte(d, n, n + 1, 0, 1) == SIZE_MAX);
      if (n > 2) CHECK(insert_byte(d, n, n - 2, n - 1, 1) == SIZE_MAX && insert_byte(d, n, 1, SIZE_MAX, 1) == SIZE_MAX);
      CHECK(!memcmp(d, s, n));
      for (size_t i = 0; i < size; i++) CHECK((i >= at && i < at + n) || a[i] == 0xee);
#endif

      memset(a, 0xee, size);
      fill_bytes(d, n, (uint8_t)(n + k));
      for (size_t i = 0; i < size; i++) CHECK(a[i] == (i >= at && i < at + n ? (uint8_t)(n + k) : 0xee));
    }
  puts("all right");
  return 0;
}
