/* Calls `programs/http.tn` and compares it with a plain parser that takes one byte at a time.
   Every input ends right before a page that may not be touched. */
#define _DEFAULT_SOURCE
#include "http.h"
#include <stdio.h>
#include <string.h>
#include <strings.h>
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

/* `SIZE[blanks][;extension]` CR LF, at most 16 digits. */
static int hex(int c) { return c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1; }
static uint64_t chunk_line(const uint8_t *b, uint64_t n, uint64_t at, uint64_t o[4]) {
  uint64_t i = at, r = WRONG;
  while (i < n && i < at + 16 && hex(b[i]) >= 0) i++;
  o[0] = o[1] = o[2] = i;
  if (i > at) {
    while (i < n && blank(b[i])) i++;
    o[1] = o[2] = i;
    int more = i < n && b[i] == ';';
    if (more) {
      i++;
      while (i < n && value(b[i])) i++;
      o[2] = i;
    }
    if ((more || o[1] == o[0]) && i < n && b[i] == '\r' && ++i < n && b[i] == '\n') i++, r = DONE;
  }
  o[3] = i;
  return r == DONE ? DONE : i == n ? PARTIAL : WRONG;
}

/* An example for callers: the whole head. Gives what `http_headers` gives. If the request line is not complete or wrong,
   only MORE or BROKEN and the place in `o[0]`. */
enum { NONE, PLAIN, CHUNKED, REFUSED, MORE, BROKEN };
static int head(const uint8_t *b, uint64_t n, uint64_t o[4]) {
  uint64_t l[4], r = http_request_line(b, n, http_empty_lines(b, n), l);
  o[0] = l[3];
  return r == DONE ? (int)http_headers(b, n, l[3], l[2], o) : r == PARTIAL ? MORE : BROKEN;
}
/* The same with a plain check of each value, one line at a time. */
static int alnum(int c) { return (c >= '0' && c <= '9') || ((c | 32) >= 'a' && (c | 32) <= 'z'); }
static int host(const uint8_t *b, uint64_t i, uint64_t e) {
  if (i < e && b[i] == '[') {
    uint64_t from = ++i;
    while (i < e && (hex(b[i]) >= 0 || b[i] == ':' || b[i] == '.')) i++;
    if (i == from || i == e || b[i++] != ']') return 0;
  } else
    while (i < e && b[i] != ':')
      if (alnum(b[i]) || (b[i] && b[i] < 128 && strchr("-._~!$&'()*+,;=", b[i]))) i++;
      else if (b[i] == '%' && i + 2 < e && hex(b[i + 1]) >= 0 && hex(b[i + 2]) >= 0) i += 3;
      else return 0;
  if (i < e && b[i++] != ':') return 0;
  while (i < e && b[i] >= '0' && b[i] <= '9') i++;
  return i == e;
}
static int head_by_line(const uint8_t *b, uint64_t n, uint64_t o[4]) {
  static const uint8_t names[3][18] = {"host", "content-length", "transfer-encoding"};
  uint64_t l[4], f[5], r = request_line(b, n, empty_lines(b, n), l), at = l[3];
  o[0] = at;
  if (r != DONE) return r == PARTIAL ? MORE : BROKEN;
  o[1] = UINT64_MAX, o[2] = o[3] = 0;
  while ((r = header_line(b, n, at, f)) == DONE) {
    int k = 0;
    while (k < 3 && !http_name_is(b, n, at, f[0], names[k], strlen((const char *)names[k]))) k++;
    if (k == 0) o[2] = !o[2] && host(b, f[1], f[3]) ? 1 : 2;
    if (k == 1) o[1] = o[1] == UINT64_MAX ? http_length(b, n, f[1], f[3]) : UINT64_MAX - 1;
    if (k == 1 && o[1] == UINT64_MAX) o[1]--;
    if (k == 2) o[3] = !o[3] && http_name_is(b, n, f[1], f[3], (const uint8_t *)"chunked", 7) ? 1 : 2;
    at = f[4];
  }
  o[0] = r == END ? f[4] - 1 : f[4];
  if (r != END) return r == PARTIAL ? MORE : BROKEN;
  if (o[2] == 2 || (l[2] > 0 && !o[2]) || o[1] == UINT64_MAX - 1 || o[3] == 2) return REFUSED;
  if (o[3]) return o[1] == UINT64_MAX && l[2] > 0 ? CHUNKED : REFUSED;
  return o[1] == UINT64_MAX ? NONE : PLAIN;
}
/* The bytes of a chunked body, put together in `to`. Gives the place after it, or 0. */
static uint64_t unchunk(const uint8_t *b, uint64_t n, uint64_t at, char *to) {
  uint64_t o[5];
  for (;;) {
    if (http_chunk_line(b, n, at, o) != DONE) return 0;
    uint64_t length = http_chunk_size(b, n, at, o[0]);
    at = o[3];
    if (length == 0) break;
    if (length > n - at || http_chunk_end(b, n, at + length) != DONE) return 0;
    memcpy(to, b + at, length);
    to += length;
    at += length + 2;
  }
  *to = 0;
  for (o[4] = at;;) {
    uint64_t r = http_header_line(b, n, o[4], o);
    if (r == END) return o[4];
    if (r != DONE) return 0;
  }
}
static int bodies(void) {
  static const struct { const char *head; int kind; uint64_t length; } heads[] = {
      {"Host: a\r\n", NONE, 0},
      {"Host: a\r\nCONTENT-length: 0012 \r\n", PLAIN, 12},
      {"Host: a\r\nContent-Length: 18446744073709551613\r\n", PLAIN, UINT64_MAX - 2},
      {"Host: a\r\nContent-Length: 18446744073709551614\r\n", REFUSED, 0},
      {"Host:\r\n", NONE, 0},
      {"Host: \t example.com:8080 \t\r\n", NONE, 0},
      {"Host: a%2Db_~!$&'()*+,;=9\r\n", NONE, 0},
      {"Host: [2001:db8::192.0.2.1]:443\r\n", NONE, 0},
      {"Host: a b\r\n", REFUSED, 0},
      {"Host: a/b\r\n", REFUSED, 0},
      {"Host: user@a\r\n", REFUSED, 0},
      {"Host: a%2\r\n", REFUSED, 0},
      {"Host: a:80a\r\n", REFUSED, 0},
      {"Host: a:80:80\r\n", REFUSED, 0},
      {"Host: []\r\n", REFUSED, 0},
      {"Host: [::1\r\n", REFUSED, 0},
      {"Host: [::1]a\r\n", REFUSED, 0},
      {"Host: a, b\r\n", REFUSED, 0},
      {"Host: \xc3\xa4\r\n", REFUSED, 0},
      {"Host: a\r\nTransfer-Encoding: Chunked\r\n", CHUNKED, 0},
      {"Host: a\r\nContent-Lengt: 1\r\nContent-Lengthy: 2\r\nContent\\Length: 3\r\n", BROKEN, 0},
      {"Host: a\r\nContent-Lengt: 1\r\nContent-Lengthy: 2\r\nContent_Length: 3\r\nContent\x0dLength: 1\r\n", BROKEN, 0},
      {"Host: a\r\nContent-Lengt: 1\r\nContent-Lengthy: 2\r\nContent_Length: 3\r\n", NONE, 0},
      {"", REFUSED, 0},
      {"Host: a\r\nhost: a\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 1\r\nContent-Length: 1\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 1, 1\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: +1\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length:\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 0x1\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 18446744073709551615\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 18446744073709551616\r\n", REFUSED, 0},
      {"Host: a\r\nContent-Length: 99999999999999999999\r\n", REFUSED, 0},
      {"Host: a\r\nTransfer-Encoding: gzip, chunked\r\n", REFUSED, 0},
      {"Host: a\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: x\r\n", REFUSED, 0},
      {"Host: a\r\nTransfer-Encoding: xchunked\r\n", REFUSED, 0},
  };
  char text[512], got[64];
  uint64_t o[4];
  for (size_t k = 0; k < sizeof heads / sizeof *heads; k++) {
    snprintf(text, sizeof text, "GET / HTTP/1.1\r\n%s\r\nrest", heads[k].head);
    int kind = head((const uint8_t *)text, strlen(text), o);
    if (kind != heads[k].kind || (kind < REFUSED && ((kind == PLAIN && o[1] != heads[k].length) || o[0] + 1 != strlen(text) - 4))) return printf("%s: %d\n", heads[k].head, kind), 1;
  }
  const char *body = "4\r\nWiki\r\n005 ; a=\"b\"\r\npedia\r\nB\r\n in\r\nchunks\r\n0\r\nX: y\r\n\r\n";
  size_t n = strlen(body);
  for (size_t len = 0; len < n; len++)
    if (unchunk((const uint8_t *)body, len, 0, got)) return printf("a chunked body cut at %zu\n", len), 1;
  if (unchunk((const uint8_t *)body, n, 0, got) != n || strcmp(got, "Wikipedia in\r\nchunks")) return printf("chunked: %s\n", got), 1;
  return 0;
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

/* One line of a chunked body, and the end of a chunk, on any bytes. */
static int compare_chunk(const uint8_t *text, size_t n) {
  uint8_t *b = page + size - n;
  memcpy(b, text, n);
  for (uint64_t at = 0; at <= n && at < 3; at++) {
    uint64_t a[4], c[4], r = http_chunk_line(b, n, at, a), want = chunk_line(b, n, at, c), left = n - at;
    if (r != want || memcmp(a, c, sizeof a)) return printf("chunk line: %d, not %d\n", (int)r, (int)want), 1;
    uint64_t v = 0;
    for (uint64_t i = at; i < a[0]; i++) v = v * 16 + hex(b[i]);
    if (http_chunk_size(b, n, at, a[0]) != v) return puts("chunk size"), 1;
    want = left == 0 ? PARTIAL : b[at] != '\r' ? WRONG : left == 1 ? PARTIAL : b[at + 1] == '\n' ? DONE : WRONG;
    if (http_chunk_end(b, n, at) != want) return puts("chunk end"), 1;
    count[r]++;
  }
  return memcmp(b, text, n) != 0;
}
static int chunks(void) {
  static const char *const texts[] = {"0123456789abcdef\r\n", "FEDCBA9876543210;\xff\t~\r\nxx", "7a \t;x=\"y\" \r\n", "0\r\n", "8 \r\n"};
  uint8_t b[64];
  for (size_t t = 0; t < sizeof texts / sizeof *texts; t++) {
    size_t n = strlen(texts[t]);
    for (size_t at = 0; at < n; at++)
      for (int c = 0; c < 256; c++) {
        memcpy(b, texts[t], n);
        b[at] = c;
        for (size_t len = at; len <= n; len++)
          if (compare_chunk(b, len)) return 1;
        memmove(b + at + 1, b + at, n - at);
        if (compare_chunk(b, n + 1)) return 1;
      }
  }
  return 0;
}

static uint32_t seed = 1;
static uint32_t draw(uint32_t k) { return ((seed = seed * 1664525 + 1013904223) >> 16) % k; }
/* Heads made of pieces with one byte changed. */
static int heads(void) {
  static const char *const lines[] = {"Host: a\r\n", "hOST:\r\n", "Host: a.b:8%0\r\n", "Host: [a:.1]:2\r\n", "Content-Length: 5\r\n", "content-LENGTH:12 \r\n",
                                      "Transfer-Encoding: chunked\r\n", "transfer-encoding:\tCHUNKED \r\n", "Content-Length: 1 2\r\n", "Transfer-Encoding: gzip\r\n",
                                      "Content-Length: 18446744073709551613\r\n", "X: Host: a\r\n", "Hos: Content-Length: 1\r\n", "Accept: */*\r\n", "\r\n", "Host\r\n", "\r"};
  uint32_t kinds[6] = {0};
  char text[256];
  for (int round = 0; round < 1000000; round++) {
    int n = sprintf(text, "GET / HTTP/1.%d\r\n", (int)draw(2)), first = n;
    if (draw(2)) n += sprintf(text + n, "%s", lines[draw(4)]);
    for (int k = draw(4); k > 0; k--) n += sprintf(text + n, "%s", lines[draw(2) ? 4 + draw(4) : draw(17)]);
    n += sprintf(text + n, "\r\n");
    if (draw(3)) text[first + draw(n - first)] = draw(4) ? "\r\n:- hHcCtT\x1a\x0d\xe8%[].@09~f/"[draw(24)] : (char)draw(256);
    if (!draw(8)) n = first + draw(n - first);
    uint8_t *b = page + size - n;
    memcpy(b, text, n);
    uint64_t a[4] = {0}, c[4] = {0};
    int kind = head(b, n, a), want = head_by_line(b, n, c);
    /* After MORE and BROKEN only the place counts: a value may have been judged whose line is not complete. */
    if (kind != want || a[0] != c[0] || (kind < MORE && memcmp(a, c, sizeof a))) {
      printf("%d, not %d\n", kind, want);
      for (int k = 0; k < 4; k++) printf("  o[%d] = %lld, not %lld\n", k, (long long)a[k], (long long)c[k]);
      fwrite(text, 1, n, stdout);
      return 1;
    }
    kinds[kind]++;
  }
  for (int k = 0; k < 6; k++)
    if (kinds[k] < 2000) return printf("only %d of kind %d\n", (int)kinds[k], k), 1;
  return 0;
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
  if (chunks() || bodies() || heads()) return 1;
  if (count[PARTIAL] < 1000 || count[WRONG] < 1000 || count[END] < 1000) return puts("too few of one kind"), 1;
  puts("all right");
  return 0;
}
