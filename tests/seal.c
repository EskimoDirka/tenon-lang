/* Seals and opens messages with `programs/chacha20.tn`: the examples of RFC 8439, and random messages against the plain
   versions. With -DAVX2 the versions for AVX2. Message and extra data end right before a page that may not be touched. */
#include "rfc8439.h"
#include "chacha20.h"
#ifdef AVX2
#define SEAL chacha20_poly1305_seal_avx2
#define OPEN chacha20_poly1305_open_avx2
#define WORDS 64
#else
#define SEAL chacha20_poly1305_seal
#define OPEN chacha20_poly1305_open
#define WORDS 16
#endif

/* 2.8: the first block gives the key for the tag, and the message starts with the second. */
static void plain_seal(uint8_t *d, uint64_t n, const uint8_t *aad, uint64_t alen, const uint32_t key[11]) {
  static uint8_t all[3 * MOST];
  uint8_t pad[64];
  block(pad, key, 0, key + 8);
  plain(d, n, key, 1, key + 8);
  uint64_t a = (alen + 15) / 16 * 16, b = (n + 15) / 16 * 16;
  memset(all, 0, a + b);
  memcpy(all, aad, alen), memcpy(all + a, d, n);
  memcpy(all + a + b, &alen, 8), memcpy(all + a + b + 8, &n, 8);
  plain_tag(d + n, all, a + b + 16, pad);
}
static const uint32_t none[WORDS];

int main(void) {
  if (WORDS == 64 && !__builtin_cpu_supports("avx2")) return puts("no AVX2"), 0;
  uint8_t want[512], aad[12], data[512];
  uint32_t key[11], same_key[11], work[WORDS];
  /* 2.8.2 */
  static const char text[] = "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
  bytes((uint8_t *)key, "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f" "070000004041424344454647");
  bytes(aad, "50515253c0c1c2c3c4c5c6c7");
  bytes(want, "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6"
              "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36"
              "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc"
              "3ff4def08e4b7a9de576d26586cec64b6116" "1ae10b594f09e26a7e902ecbd0600691");
  memcpy(data, text, 114);
  SEAL(data, 130, aad, 12, key, work);
  if (memcmp(data, want, 130)) return wrong("2.8.2");
  if (OPEN(data, 130, aad, 12, key, work) != 1 || memcmp(data, text, 114)) return wrong("2.8.2, opened");
  /* A.5 */
  static const char draft[] = "Internet-Drafts are draft documents valid for a maximum of six months and may be updated, replaced, or obsoleted by other documents at any time. It is inappropriate to use Internet-Drafts as reference material or to cite them other than as /\xe2\x80\x9cwork in progress./\xe2\x80\x9d";
  bytes((uint8_t *)key, "1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0" "000000000102030405060708");
  bytes(aad, "f33388860000000000004e91");
  uint64_t n = sizeof draft - 1;
  memcpy(data, draft, n);
  SEAL(data, n + 16, aad, 12, key, work);
  bytes(want, "64a0861575861af460f062c79be643bd" "eead9d67890cbb22392336fea1851f38");
  if (n != 265 || memcmp(data, want, 16) || memcmp(data + n, want + 16, 16)) return wrong("A.5");
  if (OPEN(data, n + 16, aad, 12, key, work) != 1 || memcmp(data, draft, n)) return wrong("A.5, opened");

  uint8_t *end = guarded(), *extra = guarded();
  static uint8_t same[MOST + 16], before[MOST];
  for (uint32_t t = 0; t < 20000; t++) {
    /* Every length up to 300 first, with each rest of the extra data. */
    uint64_t n = t <= 300 ? t : t % 8 ? NEXT % 200 : NEXT % (MOST - 15), alen = t <= 300 ? t * 7 % 50 : NEXT % 100;
    uint8_t *d = end - n - 16, *a = extra - alen;
    for (int i = 0; i < 11; i++) same_key[i] = key[i] = NEXT;
    for (uint64_t i = 0; i < alen; i++) a[i] = (uint8_t)NEXT;
    for (uint64_t i = 0; i < n + 16; i++) before[i] = same[i] = d[i] = (uint8_t)NEXT;
    plain_seal(same, n, a, alen, key);
    for (int i = 0; i < WORDS; i++) work[i] = NEXT;
    SEAL(d, n + 16, a, alen, key, work);
    if (memcmp(d, same, n + 16)) return wrong("a random message, sealed");
    if (memcmp(work, none, sizeof none) || memcmp(key, same_key, 44)) return wrong("the key or the buffer after sealing");
    /* One bit that changed, in the message, the tag, the extra data or the key. */
    uint64_t at = NEXT % (n + 16 + alen + 44);
    uint8_t bit = (uint8_t)(1 << NEXT % 8), *b = at < n + 16 ? d + at : at < n + 16 + alen ? a + (at - n - 16) : (uint8_t *)key + (at - n - 16 - alen);
    *b ^= bit;
    if (b >= d && b < end) same[at] ^= bit;
    if (OPEN(d, n + 16, a, alen, key, work) != 0) return wrong("a changed message, opened");
    if (memcmp(d, same, n + 16) || memcmp(work, none, sizeof none)) return wrong("a refused message that did not stay");
    *b ^= bit;
    if (b >= d && b < end) same[at] ^= bit;
    if (OPEN(d, n + 16, a, alen, key, work) != 1) return wrong("a right message, refused");
    if (memcmp(d, before, n) || memcmp(d + n, same + n, 16) || memcmp(work, none, sizeof none)) return wrong("a random message, opened");
  }
  puts("all right");
  return 0;
}
