/* ChaCha20 and Poly1305 written plainly from the text of RFC 8439, to compare `programs/chacha20.tn` with. */
#define _DEFAULT_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

static inline uint32_t rol(uint32_t x, int n) { return x << n | x >> (32 - n); }
static inline void quarter(uint32_t *a, uint32_t *b, uint32_t *c, uint32_t *d) {
  *a += *b, *d = rol(*d ^ *a, 16);
  *c += *d, *b = rol(*b ^ *c, 12);
  *a += *b, *d = rol(*d ^ *a, 8);
  *c += *d, *b = rol(*b ^ *c, 7);
}
static inline void block(uint8_t out[64], const uint32_t key[8], uint32_t ctr, const uint32_t nonce[3]) {
  uint32_t s[16] = {0x61707865, 0x3320646e, 0x79622d32, 0x6b206574}, w[16];
  memcpy(s + 4, key, 32);
  s[12] = ctr;
  memcpy(s + 13, nonce, 12);
  memcpy(w, s, 64);
  for (int i = 0; i < 10; i++) {
    for (int k = 0; k < 4; k++) quarter(w + k, w + 4 + k, w + 8 + k, w + 12 + k);
    for (int k = 0; k < 4; k++) quarter(w + k, w + 4 + (k + 1) % 4, w + 8 + (k + 2) % 4, w + 12 + (k + 3) % 4);
  }
  for (int i = 0; i < 16; i++) w[i] += s[i];
  memcpy(out, w, 64);
}
static inline void plain(uint8_t *d, uint64_t n, const uint32_t key[8], uint32_t ctr, const uint32_t nonce[3]) {
  uint8_t ks[64];
  for (uint64_t i = 0; i < n; i++) {
    if (i % 64 == 0) block(ks, key, ctr + (uint32_t)(i / 64), nonce);
    d[i] ^= ks[i % 64];
  }
}

/* x = x * r mod 2^130 - 5, for numbers of 17 bytes, the lowest first. */
static inline void step(uint32_t x[17], const uint8_t r[16]) {
  uint32_t out[17] = {0}, c = 0;
  for (int i = 0; i < 17; i++)
    for (int j = 0; j < 16; j++) {
      /* A byte past place 16 is 2^136 = 2^130 * 64 = 5 * 64. */
      if (i + j < 17) out[i + j] += x[i] * r[j];
      else out[i + j - 17] += x[i] * r[j] * 320;
    }
  for (int turn = 0; turn < 3; turn++) {
    for (int i = 0; i < 17; i++) c += out[i], out[i] = c & 255, c >>= 8;
    c = c * 320 + (out[16] >> 2) * 5, out[16] &= 3;
  }
  out[0] += c;
  memcpy(x, out, sizeof out);
}
static inline void plain_tag(uint8_t tag[16], const uint8_t *m, uint64_t n, const uint8_t key[32]) {
  uint8_t r[16];
  uint32_t x[17] = {0}, y[17], c = 0;
  memcpy(r, key, 16);
  for (int i = 3; i < 16; i += 4) r[i] &= 15;
  for (int i = 4; i < 16; i += 4) r[i] &= 252;
  for (uint64_t i = 0; i < n; i += 16) {
    uint64_t left = n - i < 16 ? n - i : 16;
    for (uint64_t j = 0; j < left; j++) x[j] += m[i + j];
    x[left] += 1;
    step(x, r);
  }
  for (int turn = 0; turn < 2; turn++) {
    for (int i = 0; i < 17; i++) c += x[i], x[i] = c & 255, c >>= 8;
    c = (x[16] >> 2) * 5, x[16] &= 3;
  }
  x[0] += c;
  c = 5;
  for (int i = 0; i < 17; i++) c += x[i], y[i] = c & 255, c >>= 8;
  const uint32_t *is = y[16] >> 2 ? y : x;
  c = 0;
  for (int i = 0; i < 16; i++) c += is[i] + key[16 + i], tag[i] = (uint8_t)c, c >>= 8;
}

static inline uint64_t bytes(uint8_t *out, const char *hex) {
  uint64_t n = 0;
  for (unsigned x; sscanf(hex, "%2x", &x) == 1; hex += 2) out[n++] = (uint8_t)x;
  return n;
}
static inline int wrong(const char *what) { return printf("wrong: %s\n", what), 1; }

/* Memory whose end is right before a page that may not be touched. */
enum { MOST = 4096 };
static inline uint8_t *guarded(void) {
  uint8_t *page = mmap(0, 2 * MOST, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (page == MAP_FAILED || mprotect(page + MOST, MOST, PROT_NONE)) exit(wrong("mmap"));
  return page + MOST;
}
static uint64_t seed = 1;
#define NEXT (seed = seed * 6364136223846793005u + 1442695040888963407u, (uint32_t)(seed >> 32))
