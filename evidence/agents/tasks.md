# Tasks

## heap_alloc
`heap` holds `cap` bytes in units of 16 bytes, and `map` one byte for each of the `m` units: 0 free, 1 the first unit of a taken block, 2 a later one. `m` is at most the number of whole units in `heap`. Take a block of at least `n` bytes: the smallest number of whole units that holds them, one unit if `n` is 0. Return the first place where so many units in a row are free, or null if there is none. Mark the units of the block in `map` and change nothing else there.

## heap_free
The same `heap` and `map`. Give the block that starts at `p` back: mark its units as free, all of them and no others, and return how many there were. If `p` is null or not the start of a taken block, change nothing and return 0.

## crc32
Return the CRC-32 of the `n` bytes of `d`, as in zlib, gzip and PNG: polynomial 0xedb88320 with the lowest bit first, the register starts as all ones, and the result is inverted. No bytes give 0.

## mod_add256
`a`, `b` and `m` are 256-bit numbers in four 64-bit words, lowest first. `a` and `b` are below `m`. Store `(a + b) mod m` in `r`. The sum may need 257 bits.

## parse_u64
Read a decimal number from the start of `s`, which has `n` bytes. Take as many digits as there are, but stop before a digit that would make the number too large for 64 bits. Return how many digits were taken, and store their number in `v[0]`; with no digit at all, both are 0. `n` may be 0.

## find_crlf
Return the index of the first byte pair 13, 10 in `buf`, which has `n` bytes, or 0xffffffffffffffff if there is none. `n` may be 0.
