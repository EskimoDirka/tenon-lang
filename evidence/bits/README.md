# Sums of bits, 2027-01-02

What D172 adds: claims about sums without carry, as in checksums, are settled by algebra in `src/bits.rs`.

- **Proven** (L2; the sums by our algebra, the rest by Z3 and Bitwuzla): `tests/programs/crc_tables.tn`, CRC-32 of any number of bytes, eight at a time, in about 5 s. Z3 alone found no answer in 85 s.
- **Tested:** `tests/bits.rs`. Each rule on 6000 random terms against plain numbers, each conclusion from 600 random sets of equations against Z3, claims with one condition left out, and eight wrong versions of the program.
- **Planted bugs:** `python3 evidence/bits/sabotage.py` breaks the new code on purpose. All 22 were noticed on 2027-01-02, four of them only after a test was added or sharpened.
- **Other programs:** old and new checker gave the same report on 147 of 148 blocks (`evidence/speed/refusals.py`, one edit each, seed 11, stopped after nine minutes). The other one is the new program.
