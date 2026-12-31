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

**Left to the caller, and needed against request smuggling:** these blocks read lines, they do not judge what the headers say. Refuse a request with both `Content-Length` and `Transfer-Encoding`, with more than one `Content-Length` or `Host`, or with a `Content-Length` that is not a plain number.

## The contracts, challenged

Another agent, who saw the task and the contracts but not the code, wrote a parser from the task alone and put its answers into the contracts, more than 6 million times: all short strings over small alphabets, good lines cut at every place, every byte value at every place. One difference: the answer for a CR at the start of the request line, which the task did not mention, and which is now described above. An answer of 0, 2 or 3 never changed when more bytes came.

## The same answers as `httparse` 1.10.1?

**Tested.** 3 million requests, made from four by up to three random changes and often cut off: 1,099,460 complete, 708,626 incomplete, 1,191,914 refused. The answer and every place in the text are the same, except in 69,526 cases of three kinds:

| Kind | `httparse` | Here |
|---|---|---|
| a line that ends in LF alone, 54,372 | accepts it | refuses it; RFC 9112 allows both |
| a target with bytes that are not UTF-8, 15,098 | refuses it | accepts it, as other C parsers do |
| `HTTP/1.2` to `HTTP/1.9`, 56 | refuses it | accepts it and returns the digit |

`tests/http.c` compares with a plain parser of its own instead, on every byte value at every place of a few requests.

## Speed

Medians of 101 pairs, three runs. `httparse` is built as usual and picks AVX2 when it runs.

| Request | Bytes | Tenon, ns | Tenon / `httparse` |
|---|---|---|---|
| short, 2 headers | 68 | 40 to 42 | 1.01 to 1.03 |
| for an API, 7 headers | 266 | 112 to 121 | 1.07 to 1.10 |
| from a browser, 9 headers | 720 | 184 to 192 | 0.95 to 0.96 |

The first version, one byte at a time, took 1.6 to 3.0 times as long as `httparse`.

## Time to check

The whole file takes about 30 s, one of the larger blocks 5 to 7 s. With `tenon serve`, eight wrong edits of `http_request_line` and `http_header_line` took 0.8 to 1.9 s, and three of `http_value_end`, which reads 16 bytes on each pass, 2 to 9 s.

## What got in the way

Really in the way:

1. **Results in memory that build on each other** were refused. Mended in the checker (D127).
2. **No contract for a list of unknown length.** It decided the shape of the parser: one call for each line.
3. **No names for a condition with a parameter.** The set of characters allowed in a name stands in the contracts of three blocks, twice in each, and `http_request_line` repeats one condition seven times. `def` takes no parameters and cannot read results in memory.

Noticed, but easy to work around:

4. No instruction compares bytes for smaller or larger 16 at a time (`pminub`, `psubusb`), so the code takes 8 at a time with arithmetic.
5. No constant tables. A table of 256 entries for the characters in names would have to come from the caller.
6. With all results in one contract, `http_request_line` first ran out of budget with two of four other solver seeds. Reading the empty lines in a block of their own mended it.
