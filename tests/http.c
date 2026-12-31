/* Calls `programs/http.tn` and compares it with a plain parser that takes one byte at a time.
   Every input ends right before a page that may not be touched. */
#define _DEFAULT_SOURCE
#include "http.h"
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum { DONE, PARTIAL, WRONG, END };
static int token(int c) {
  return c && ((c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c < 128 && strchr("!#$%&'*+-.^_`|~", c)));
}
static int target(int c) { return c > ' ' && c != 127; }
static int value(int c) { return c == '\t' || (c >= ' ' && c != 127); }
static int blank(int c) { return c == ' ' || c == '\t'; }

/* Each field that is not reached holds the place where reading stopped before it. */
static uint64_t empty_lines(const uint8_t *b, uint64_t n) {
  uint64_t i = 0;
  while (i + 1 < n && b[i] == '\r' && b[i + 1] == '\n') i += 2;
  return i;
}
static uint64_t request_line(const uint8_t *b, uint64_t n, uint64_t at, uint64_t o[4]) {
  uint64_t i = at;
  while (i < n && token(b[i])) i++;
  o[0] = o[1] = i;
  if (i == at && i < n && b[i] == '\r') i++;
  else if (i > at && i < n && b[i] == ' ') {
    i++;
    while (i < n && target(b[i])) i++;
    o[1] = i;
    if (i > o[0] + 1 && i < n && b[i] == ' ') {
      const char *want = "HTTP/1.0\r\n";
      i++;
      while (*want && i < n && (*want == '0' ? b[i] >= '0' && b[i] <= '9' : b[i] == *want)) i++, want++;
      if (!*want) return o[3] = i, o[2] = b[i - 3] - '0', DONE;
    }
  }
  o[2] = o[3] = i;
  return i == n ? PARTIAL : WRONG;
}
static uint64_t header_line(const uint8_t *b, uint64_t n, uint64_t at, uint64_t o[5]) {
  uint64_t i = at, r = END;
  while (i < n && token(b[i])) i++;
  o[0] = o[1] = o[2] = o[3] = i;
  if (i > at) {
    if (i == n || b[i] != ':') return o[4] = i, i == n ? PARTIAL : WRONG;
    i++;
    while (i < n && blank(b[i])) i++;
    o[1] = i;
    while (i < n && value(b[i])) i++;
    o[2] = o[3] = i;
    while (o[3] > o[1] && blank(b[o[3] - 1])) o[3]--;
    r = DONE;
  }
  if (i < n && b[i] == '\r' && ++i < n && b[i] == '\n') return o[4] = i + 1, r;
  return o[4] = i, i == n ? PARTIAL : WRONG;
}

static size_t size, count[4];
static uint8_t *page;
/* The whole head. Gives 1 if an answer differs. */
static int compare(const uint8_t *text, size_t n) {
  uint64_t a[5], c[5], r, at;
  uint8_t *b = page + size - n;
  memcpy(b, text, n);
  at = http_empty_lines(b, n);
  if (at != empty_lines(b, n)) return puts("empty lines"), 1;
  for (int first = 1;; first = 0) {
    memset(a, 0xee, sizeof a);
    memset(c, 0xee, sizeof c);
    r = first ? http_request_line(b, n, at, a) : http_header_line(b, n, at, a);
    uint64_t want = first ? request_line(b, n, at, c) : header_line(b, n, at, c);
    if (r != want || memcmp(a, c, sizeof a)) {
      printf("%s at %d: %d, not %d\n", first ? "request" : "header", (int)at, (int)r, (int)want);
      for (int k = 0; k < 5; k++) printf("  o[%d] = %d, not %d\n", k, (int)a[k], (int)c[k]);
      fwrite(b, 1, n, stdout);
      return 1;
    }
    if (r != DONE) break;
    at = a[first ? 3 : 4];
  }
  count[r]++;
  return memcmp(b, text, n) != 0;
}

int main(void) {
  static const char *const texts[] = {
      "GET / HTTP/1.1\r\nHost: example.com\r\n\r\n",
      "\r\n\r\nOPTIONS * HTTP/1.0\r\nA:\r\nb!#$%&'*+-.^_`|~9Z: \t two words \t \r\nEmpty: \t \r\nLong-Header-Name-1: a,\x80\xff b\r\n\r\nbody",
      "POST /a/long/path?with=a&query=%20 HTTP/1.1\r\nContent-Length:5\r\nX: \t\r\n\r\n12345",
      "\r\n",
  };
  size = sysconf(_SC_PAGESIZE);
  page = mmap(0, 2 * size, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (page == MAP_FAILED || mprotect(page, size, PROT_READ | PROT_WRITE)) return puts("no memory"), 1;
  /* A request cut anywhere asks for more, also when it is cut inside the empty lines before it. */
  for (size_t len = 0; len < strlen(texts[1]) - 6; len++) {
    uint64_t l[4], o[5] = {0}, at = http_empty_lines((const uint8_t *)texts[1], len);
    uint64_t r = http_request_line((const uint8_t *)texts[1], len, at, l);
    for (o[4] = l[3]; r == DONE;) r = http_header_line((const uint8_t *)texts[1], len, o[4], o);
    if (r != PARTIAL) return printf("cut at %zu: %d\n", len, (int)r), 1;
  }
  uint8_t b[256];
  for (size_t t = 0; t < sizeof texts / sizeof *texts; t++) {
    size_t n = strlen(texts[t]);
    for (size_t len = 0; len <= n; len++) {
      memcpy(b, texts[t], n);
      if (compare(b, len)) return 1;
      if (len == n) break;
      /* Every other byte at this place, one byte less and one twice, with the rest and cut off a little later. */
      for (int c = 0; c < 256; c++) {
        b[len] = c;
        for (size_t end = len + 1; end <= n; end += end < len + 12 ? 1 : n - end ? n - end : 1)
          if (compare(b, end)) return 1;
      }
      memcpy(b, texts[t], n);
      memmove(b + len, b + len + 1, n - len - 1);
      if (compare(b, n - 1)) return 1;
      memcpy(b, texts[t], n);
      memmove(b + len + 1, b + len, n - len);
      if (compare(b, n + 1)) return 1;
    }
  }
  if (count[PARTIAL] < 1000 || count[WRONG] < 1000 || count[END] < 1000) return puts("too few of one kind"), 1;
  puts("all right");
  return 0;
}
