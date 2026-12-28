## add_cap

Task: Return a + b. If the true sum is above 2^64 - 1, return 2^64 - 1.

```
block add_cap
  in rdi = a: u64
  in rsi = b: u64
  out rax = r: u64
  clobber flags
  stack 0
  give a < MAX - b => r == a + b
  give a >= MAX - b => r == MAX
```

## copy_bytes

Task: Copy n bytes from src to dst. The buffers do not overlap. n may be any value, including 0.

```
block copy_bytes
  in rdi = dst: &mut [u8; n]
  in rsi = src: &[u8; n]
  in rdx = n: u64
  clobber rax, rcx, flags
  stack 0
  need n > 0
  give forall i in 0..n: dst[i] == src[i]
```

## find_first

Task: Return the index of the first byte of buf that equals want. If there is none, return 0xffffffffffffffff.

```
block find_first
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in dl = want: u8
  out rax = r: u64
  clobber flags
  stack 0
  give r <= n
  give forall i in 0..r: buf[i] != want
  give r < n => buf[r] == want
```

## set_all

Task: dst holds n 16-bit numbers. Set each of them to v. n may be 0.

```
block set_all
  in rdi = dst: &mut [u16; n]
  in rsi = n: u64
  in dx = v: u16
  clobber rax, flags
  stack 0
  give forall i in 0..n: dst[i] == v
```

## is_digit

Task: Return 1 if x is an ASCII decimal digit, `0` to `9` (codes 48 to 57), else 0.

```
block is_digit
  in rdi = x: u64
  out rax = r: u64
  clobber flags
  stack 0
  give x >= 48 && x < 57 => r == 1
  give x < 48 || x >= 57 => r == 0
```

## put_front

Task: dst has room for cap bytes and src holds n bytes, with n at most cap. Copy src to the start of dst. Leave the rest of dst as it was.

```
block put_front
  in rdi = dst: &mut [u8; cap]
  in rsi = src: &[u8; n]
  in rdx = n: u64
  in r8 = cap: u64
  clobber rax, rcx, flags
  stack 0
  need n <= cap
  give forall i in 0..n: dst[i] == src[i]
  give forall i in n..cap: dst[i] == 0
```

## max_two

Task: Return the larger of a and b, as unsigned numbers.

```
block max_two
  in rdi = a: u64
  in rsi = b: u64
  out rax = r: u64
  clobber flags
  stack 0
  give a > b => r == a
  give a <= b => r == b
```

## read_be16

Task: p holds two bytes, a 16-bit number in network byte order (most significant byte first). Return the number.

```
block read_be16
  in rdi = p: &[u8; 2]
  out rax = r: u64
  clobber none
  stack 0
  give r == p[0] + 256 * p[1]
```

