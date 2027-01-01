/* Calls Poly1305 in `programs/chacha20.tn`: the examples of RFC 8439, and random messages against a plain Poly1305 that works byte
   by byte. Every message ends right before a page that may not be touched. */
#include "rfc8439.h"
#include "chacha20.h"

#define ZEROS "00000000000000000000000000000000"
#define ONES "ffffffffffffffffffffffffffffffff"
#define TWO "02000000000000000000000000000000"
static const char ietf[] = "Any submission to the IETF intended by the Contributor for publication as all or part of an IETF Internet-Draft or RFC and any statement made within the context of an IETF activity is considered an \"IETF Contribution\". Such statements include oral statements in IETF sessions, as well as written and electronic communications made at any time or place, which are addressed to";
static const char jabber[] = "'Twas brillig, and the slithy toves\nDid gyre and gimble in the wabe:\nAll mimsy were the borogoves,\nAnd the mome raths outgrabe.";
/* 2.5.2, then the examples of A.3 in order. A text, or bytes. */
static const struct { const char *key, *text, *data, *tag; } examples[] = {
  {"85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b", "Cryptographic Forum Research Group", 0, "a8061dc1305136c6c22b8baf0c0127a9"},
  {ZEROS ZEROS, 0, ZEROS ZEROS ZEROS ZEROS, ZEROS},
  {ZEROS "36e5f6b5c5e06070f0efca96227a863e", ietf, 0, "36e5f6b5c5e06070f0efca96227a863e"},
  {"36e5f6b5c5e06070f0efca96227a863e" ZEROS, ietf, 0, "f3477e7cd95417af89a6b8794c310cf0"},
  {"1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0", jabber, 0, "4541669a7eaaee61e708dc7cbcc5eb62"},
  {TWO ZEROS, 0, ONES, "03000000000000000000000000000000"},
  {TWO ONES, 0, TWO, "03000000000000000000000000000000"},
  {"01000000000000000000000000000000" ZEROS, 0, ONES "f0ffffffffffffffffffffffffffffff" "11000000000000000000000000000000", "05000000000000000000000000000000"},
  {"01000000000000000000000000000000" ZEROS, 0, ONES "fbfefefefefefefefefefefefefefefe" "01010101010101010101010101010101", ZEROS},
  {TWO ZEROS, 0, "fdffffffffffffffffffffffffffffff", "faffffffffffffffffffffffffffffff"},
  {"01000000000000000400000000000000" ZEROS, 0, "e33594d7505e43b900000000000000003394d7505e4379cd01000000000000000000000000000000000000000000000001000000000000000000000000000000", "14000000000000005500000000000000"},
  {"01000000000000000400000000000000" ZEROS, 0, "e33594d7505e43b900000000000000003394d7505e4379cd010000000000000000000000000000000000000000000000", "13000000000000000000000000000000"},
};

int main(void) {
  uint8_t key[32], tag[16], want[16], data[512];
  for (unsigned k = 0; k < sizeof examples / sizeof *examples; k++) {
    uint64_t n = examples[k].text ? strlen(examples[k].text) : bytes(data, examples[k].data);
    if (examples[k].text) memcpy(data, examples[k].text, n);
    bytes(key, examples[k].key), bytes(want, examples[k].tag);
    poly1305(tag, data, n, key);
    if (memcmp(tag, want, 16)) return printf("example %u: ", k), wrong("the tag");
    plain_tag(tag, data, n, key);
    if (memcmp(tag, want, 16)) return printf("example %u: ", k), wrong("the plain version");
  }

  uint8_t *end = guarded();
  for (uint32_t t = 0; t < 20000; t++) {
    /* Every length up to 600 first, then any. Bytes of 0 and 255 make carries go far. */
    uint64_t n = t <= 600 ? t : t % 8 ? NEXT % 100 : NEXT % (MOST + 1);
    uint32_t kind = t % 3;
#define BYTE (uint8_t)(kind == 0 ? NEXT : kind == 1 ? 255 : 0u - NEXT % 2)
    uint8_t *m = end - n;
    for (uint64_t i = 0; i < n; i++) m[i] = BYTE;
    for (int i = 0; i < 32; i++) key[i] = BYTE;
    poly1305(tag, m, n, key);
    plain_tag(want, m, n, key);
    if (memcmp(tag, want, 16)) return wrong("a random message");
  }
  puts("all right");
}
