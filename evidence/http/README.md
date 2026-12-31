# The HTTP request parser (D128)

`programs/http.tn`, measured on 2026-12-30 on an Intel Xeon with 4 cores. Repeat with `python3 bench/http/run.py`.

## How a caller uses it

```c
uint64_t l[4], o[5], r, at = http_empty_lines(b, n);
r = http_request_line(b, n, at, l);     /* method at..l[0], target l[0] + 1..l[1], HTTP/1.l[2], next line at l[3] */
for (o[4] = l[3]; r == 0;) {
  at = o[4];
  r = http_header_line(b, n, at, o);    /* if 0: name at..o[0], value o[1]..o[3], next line at o[4] */
}
/* r: 3 all headers read, the body starts at o[4]; 1 more bytes needed; 2 wrong byte at o[4] */
```

After 1, wait for more bytes and call again: for a header, from the start of the same line; for the request line, **from `http_empty_lines` on**. A CR alone at the end gives 1, since it may begin an empty line. With the old `at`, the `\r\n` that follows would be refused.

**All headers in one call, and where the body ends (D139).** If two servers disagree about the end of a body, a second request can hide in the first. `http_headers` reads every header line and judges the three that decide it:

```c
uint64_t l[4], o[4], r = http_request_line(b, n, http_empty_lines(b, n), l);
if (r == 0) r = http_headers(b, n, l[3], l[2], o);
/* r: 0 no body, 1 a body of o[1] bytes, 2 a body in chunks, 3 refuse the request, 4 more bytes needed, 5 wrong byte at o[0].
   For 0 to 3 the head ends at o[0] and the body starts at o[0] + 1.
   Why 3: o[1] Content-Length, MAX if there is none, MAX - 1 if it is wrong; o[2] Host and o[3] Transfer-Encoding, 0 none, 1 good, 2 wrong */
```

(These numbers differ from those of `http_request_line`, where 1 asks for more bytes and 2 is a wrong byte.)

It refuses any of the three that comes twice, both ways to give the length, a missing `Host` from HTTP/1.1 on, `Transfer-Encoding` in HTTP/1.0 or with anything but `chunked`, a length that is not a plain number below 2^64 - 2, and a `Host` that is not one name or address with at most one port. **Proven**, with two solvers: all of this, as its contract says it. The contract follows the text byte by byte, so nothing between the first header and the body is left to the caller. **Left to the caller:** the order of these three calls.

**Not checked in `Host`:** a name is any text that RFC 3986 allows as a registered name, also an empty one; between `[` and `]` any hexadecimal digits, colons and dots are taken, so `[:.:]` passes, and the rare form `[v1.x]` is refused; a port is any digits, also none.

`http_headers` says whether `Host` is good, not where its value is. A caller who needs the value, or a table of all headers, still reads line by line, as above, and compares names with `http_name_is`.

`http_chunk_line`, `http_chunk_size` and `http_chunk_end` then read a chunked body, as in `unchunk` there.

## The contracts, challenged

Another agent, who saw the task and the contracts but not the code, wrote a parser from the task alone and put its answers into the contracts, more than 6 million times: all short strings over small alphabets, good lines cut at every place, every byte value at every place. One difference: the answer for a CR at the start of the request line, which the task did not mention, and which is now described above. An answer of 0, 2 or 3 never changed when more bytes came.

The contracts for bodies went the same way: 65,000 chunk lines with every possible answer for most of them, numbers around 2^64, all pairs of bytes for names. No fault was found. For the blocks of D134 it was 430,000 random heads, with no fault either. For `http_headers` (D139) it was 2.6 million random requests and 473,180 short texts, and 1.9 million more against the built code, with no fault; the three blocks for one byte of a value were checked by reading only. The shorter headers of three older blocks were written out and compared by another agent: equal, line by line.

## The same answers as `httparse` 1.10.1?

**Tested.** 3 million requests, made from four by up to three random changes and often cut off: 1,099,460 complete, 708,626 incomplete, 1,191,914 refused. The answer and every place in the text are the same, except in 69,526 cases of three kinds:

| Kind | `httparse` | Here |
|---|---|---|
| a line that ends in LF alone, 54,372 | accepts it | refuses it; RFC 9112 allows both |
| a target with bytes that are not UTF-8, 15,098 | refuses it | accepts it, as other C parsers do |
| `HTTP/1.2` to `HTTP/1.9`, 56 | refuses it | accepts it and returns the digit |

`tests/http.c` compares with a plain parser of its own instead, on every byte value at every place of a few requests.

A million random chunk lines: 215,673 complete, 149,187 incomplete, 635,140 refused. The size and the end are the same as with `httparse`, which also accepts a line without any digit (as size 0), control characters in an extension, and blanks with no extension after them.

A million heads made of good and bad header lines, two thirds of them with one byte changed and some cut off, give the same answer and the same four numbers with `http_headers` and with a plain reader in `tests/http.c` that goes through the lines one by one.

## Speed

Medians of 101 pairs, three runs. `httparse` is built as usual and picks AVX2 when it runs.

| Request | Bytes | Tenon, ns | Tenon / `httparse` |
|---|---|---|---|
| short, 2 headers | 68 | 40 to 42 | 1.01 to 1.03 |
| for an API, 7 headers | 266 | 112 to 121 | 1.07 to 1.10 |
| from a browser, 9 headers | 720 | 184 to 192 | 0.95 to 0.96 |

The line before a chunk takes 1.4 to 2.3 times as long as with `httparse`, and about the same with an extension: some nanoseconds for each chunk. These ratios move by up to a third from build to build. Placing each block at a multiple of 16, 32 or 64 bytes made no difference that shows.

Reading all headers with `http_headers`, against `httparse::parse_headers` and a loop in Rust that compares the names and reads the length, but does not look at the value of `Host`:

| Headers of | Tenon, ns | Rust, ns | Ratio |
|---|---|---|---|
| short | 63 to 64 | 49 to 52 | 1.22 to 1.28 |
| API | 166 to 168 | 131 to 134 | 1.25 to 1.28 |
| browser | 202 to 208 | 212 to 225 | 0.93 to 0.96 |

Measured after four small decisions became blocks of their own (D142). The same block without them took 74 to 76, 166 to 170 and 211 to 212 ns on that day.

The first version, one byte at a time, took 1.6 to 3.0 times as long as `httparse`.

## Time to check

`http_headers` alone takes 22 to 29 s with five Z3 seeds, the whole file 64 s. It took 73 to 96 s at first. Induction before all other ways (D141) made that 31 to 39 s, and fewer paths (D142) the rest. That is still far from one second. Five wrong edits of it take 7 to 58 s to be refused; before D141 most took about 2 minutes. The seven small blocks beside it take less than a second each, which is why they are blocks of their own.

With `tenon serve`, eight wrong edits of `http_request_line` and `http_header_line` took 0.8 to 1.9 s, and three of `http_value_end`, which reads 16 bytes on each pass, 2 to 9 s.

## What got in the way

Really in the way:

1. **Results in memory that build on each other** were refused. Mended in the checker (D127).
2. **No contract for a list of unknown length.** It decided the shape of the parser: one call for each line. Simple lists work since D132, the full table of headers does not. The rule for the body needs no list: its contract is a small machine that reads the text byte by byte, written as sequences (D139).
3. **No names for a condition with a parameter.** The set of characters allowed in a name stood in three contracts, twice in each, and `http_request_line` repeated one condition seven times. Mended (D130).

Noticed, but easy to work around:

4. No instruction compares bytes for smaller or larger 16 at a time (`pminub`, `psubusb`), so the code takes 8 at a time with arithmetic.
5. No constant tables. A table of 256 entries for the characters in names would have to come from the caller.
6. With all results in one contract, `http_request_line` first ran out of budget with two of four other solver seeds. Reading the empty lines in a block of their own mended it.
7. The check for one result ran out of budget with two of five solver seeds when a contract had both places that build on each other and a sequence. Two blocks instead of one mended it (D131).
8. The first contract for all headers found the names by looking back from the start of a line, `b[line[k] + 3]`. The solver could not follow a place that is itself computed. Counting back from the colon, `b[k - 1]`, made the same proof take seconds.
