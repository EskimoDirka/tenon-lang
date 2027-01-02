/* Runs the blocks of programs/sha256.tn from C: the examples of FIPS 180-4, and messages of every length up to 300 beside
   a plain version that is written from the standard. With -DSHA the version for CPUs with the SHA instructions. Each message ends where a page ends, so one byte too many is a crash. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include "sha256.h"
#ifdef SHA
#define HASH sha256_sha
#else
#define HASH sha256
#endif

static uint32_t rot(uint32_t x, int n) { return x >> n | x << (32 - n); }
/* The first 32 bits of the fraction of a root, found with whole numbers: the largest r with r^k <= p * 2^(32 k). */
static uint32_t root(uint32_t p, int k) {
    unsigned __int128 r = 0;
    for (int b = 36; b >= 0; b--) {
        unsigned __int128 t = r | (unsigned __int128)1 << b;
        /* t has 37 bits at most, so t^3 fits in 111 and p * 2^96 in 105. */
        unsigned __int128 v = k == 2 ? t * t : t * t * t;
        if (v <= (unsigned __int128)p << (32 * k)) r = t;
    }
    return (uint32_t)r;
}
static void plain(const uint8_t *d, size_t n, uint8_t out[32]) {
    uint32_t h[8], k[64];
    int found = 0;
    for (uint32_t p = 2; found < 64; p++) {
        int prime = 1;
        for (uint32_t q = 2; q * q <= p; q++) prime &= p % q != 0;
        if (!prime) continue;
        if (found < 8) h[found] = root(p, 2);
        k[found++] = root(p, 3);
    }
    size_t size = (n + 8) / 64 + 1;
    uint8_t *m = calloc(size, 64);
    if (n) memcpy(m, d, n);
    m[n] = 0x80;
    for (int i = 0; i < 8; i++) m[64 * size - 1 - i] = (uint8_t)((uint64_t)n * 8 >> 8 * i);
    for (size_t b = 0; b < size; b++) {
        uint32_t w[64], s[8];
        for (int i = 0; i < 16; i++) w[i] = (uint32_t)m[64 * b + 4 * i] << 24 | m[64 * b + 4 * i + 1] << 16 | m[64 * b + 4 * i + 2] << 8 | m[64 * b + 4 * i + 3];
        for (int i = 16; i < 64; i++) {
            uint32_t x = w[i - 15], y = w[i - 2];
            w[i] = (rot(y, 17) ^ rot(y, 19) ^ y >> 10) + w[i - 7] + (rot(x, 7) ^ rot(x, 18) ^ x >> 3) + w[i - 16];
        }
        memcpy(s, h, 32);
        for (int i = 0; i < 64; i++) {
            uint32_t t1 = s[7] + (rot(s[4], 6) ^ rot(s[4], 11) ^ rot(s[4], 25)) + ((s[4] & s[5]) ^ (~s[4] & s[6])) + k[i] + w[i];
            uint32_t t2 = (rot(s[0], 2) ^ rot(s[0], 13) ^ rot(s[0], 22)) + ((s[0] & s[1]) ^ (s[0] & s[2]) ^ (s[1] & s[2]));
            memmove(s + 1, s, 28);
            s[4] += t1;
            s[0] = t1 + t2;
        }
        for (int i = 0; i < 8; i++) h[i] += s[i];
    }
    for (int i = 0; i < 32; i++) out[i] = (uint8_t)(h[i / 4] >> (24 - 8 * (i % 4)));
    free(m);
}

static uint32_t work[136];
static void is(const char *what, const uint8_t *d, size_t n, const char *hex) {
    uint8_t out[32];
    char text[65];
    memset(work, 0xff, sizeof work);
    HASH(d, n, out, work);
    for (int i = 0; i < 32; i++) sprintf(text + 2 * i, "%02x", out[i]);
    if (strcmp(text, hex)) { printf("%s: %s\n", what, text); exit(1); }
    for (int i = 0; i < 72; i++) if (work[i]) { printf("%s: word %d of the work space is left\n", what, i); exit(1); }
}

int main(void) {
    is("nothing", (const uint8_t *)"", 0, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    is("abc", (const uint8_t *)"abc", 3, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    is("two blocks", (const uint8_t *)"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq", 56, "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    size_t room = 1 << 20;
    uint8_t *p = mmap(0, room + 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED || mprotect(p + room, 4096, PROT_NONE)) return 1;
    memset(p, 'a', room);
    is("a million", p + room - 1000000, 1000000, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    srand(1);
    for (size_t n = 0; n < 1500; n++) {
        size_t len = n < 300 ? n : (size_t)rand() % 3000;
        uint8_t *d = p + room - len, x[32], y[32];
        for (size_t i = 0; i < len; i++) d[i] = (uint8_t)(rand() >> 8);
        HASH(d, len, x, work);
        plain(d, len, y);
        if (memcmp(x, y, 32)) { printf("another result for %zu bytes\n", len); return 1; }
    }
    puts("all right");
    return 0;
}
