/* Calls the cipher in `programs/chacha20.tn`: the examples of RFC 8439, and random messages against a plain ChaCha20. With -DAVX2 the version for AVX2. Every message ends right before a page that may not be touched. */
#include "rfc8439.h"
#include "chacha20.h"
#ifdef AVX2
#define XOR chacha20_xor_avx2
#define WORDS 64
#else
#define XOR chacha20_xor
#define WORDS 16
#endif

int main(void) {
  if (WORDS == 64 && !__builtin_cpu_supports("avx2")) return puts("no AVX2"), 0;
  uint8_t want[128];
  uint32_t key[8], nonce[3], o[WORDS];
  /* 2.3.2, one block. */
  bytes((uint8_t *)key, "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
  bytes((uint8_t *)nonce, "000000090000004a00000000");
  bytes(want, "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e"
              "d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e");
  chacha20_block(o, key, nonce, 1, 0);
  if (memcmp(o, want, 64)) return wrong("2.3.2");
  chacha20_block(o, key, nonce, 0, 1);
  if (memcmp(o, want, 64)) return wrong("2.3.2, as the block after number 0");
  /* 2.4.2, a message. */
  uint8_t text[] = "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
  bytes((uint8_t *)nonce, "000000000000004a00000000");
  bytes(want, "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b"
              "f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8"
              "07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736"
              "5af90bbf74a35be6b40b8eedf2785e42874d");
  XOR(text, 114, key, 1, nonce, o);
  if (memcmp(text, want, 114)) return wrong("2.4.2");
  /* A.1, test vector 1. */
  memset(key, 0, 32), memset(nonce, 0, 12);
  bytes(want, "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7"
              "da41597c5157488d7724e03fb8d84a376a43b8f41518a11cc387b669b2ee6586");
  chacha20_block(o, key, nonce, 0, 0);
  if (memcmp(o, want, 64)) return wrong("A.1");

  uint8_t *end = guarded(), same[MOST];
  for (uint32_t t = 0; t < 20000; t++) {
    /* Every length up to 600 first, then any. The last block numbers that exist come up too. */
    uint64_t n = t <= 600 ? t : NEXT % (MOST + 1);
    uint32_t blocks = (uint32_t)((n + 63) / 64), ctr = t % 3 ? NEXT : 0u - blocks;
    if ((uint64_t)ctr + blocks > 1ull << 32) ctr = 0;
    for (int i = 0; i < 8; i++) key[i] = NEXT;
    for (int i = 0; i < 3; i++) nonce[i] = NEXT;
    uint8_t *d = end - n;
    for (uint64_t i = 0; i < n; i++) same[i] = d[i] = (uint8_t)NEXT;
    XOR(d, n, key, ctr, nonce, o);
    plain(same, n, key, ctr, nonce);
    if (memcmp(d, same, n)) return wrong("a random message");
    for (int i = 0; i < WORDS; i++) if (o[i]) return wrong("the key stream is not cleared");
  }
  puts("all right");
}
