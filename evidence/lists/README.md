# Lists with numbers as links, 2027-01-02

`programs/list.tn` has a linked list over two arrays: `next[i]` is the node after `i`, and `rank[i]` is a number that falls along the list and is 0 outside it. SPEC.md section 18 explains the pattern, D168 the choice.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds): `list_has` returns 1 exactly if a node of the list has the key. `list_push`, `list_insert_after` and `list_remove_after` change exactly the links that their `give` lines name, and the list is one again afterwards. All five blocks take about 5 s to check.
- **Proven with Z3 and its usual seed:** the search in an ordered tree, `samples/tree_has.tn`.
- **Tested:** 300,000 random steps against the same list in Rust and 200,000 in C (`tests/list.c`). 17 planted mistakes are refused (`tests/list.rs`).
- **Assumed:** the first list. A C caller starts with all ranks 0 and `head` at `UINT64_MAX`, and changes `next` and `rank` only through these blocks.
- **Not done:** no second agent has challenged the contracts, and no fresh agent has written a list.

## Speed

`python3 bench/list/run.py`, one Intel Xeon at 2.1 GHz, best of 15 rounds, two runs, nanoseconds. "Rust" is safe Rust with the same arrays and no ranks. "Boxes" is the usual `Option<Box<Node>>`. A search looks for a key that is not there.

| What | Tenon | Rust | Boxes | Tenon / Rust |
|---|---|---|---|---|
| search 10 nodes | 5.8, 7.9 | 6.6, 11.5 | 4.2, 7.6 | 0.68, 0.88 |
| search 1000 | 1466, 1613 | 1458, 1620 | 1461, 1683 | 1.00, 1.01 |
| search 1000, places at random | 1451, 1613 | 1448, 1605 | 1455, 2088 | 1.00 |
| search 100,000 | 153637, 183860 | 151964, 181916 | 215344, 229948 | 1.01 |
| search 100,000, places at random | 864473, 1737608 | 824012, 1835793 | 4004492, 5736120 | 0.95, 1.05 |
| add at the front, any length | 1.2, 1.7 | 0.9, 1.2 | | 1.33 to 1.46 |
| insert in the middle and remove, 10 nodes | 10.9, 13.0 | 3.0, 4.0 | | 3.2, 3.6 |
| the same, 1000 | 341, 557 | 3.0, 4.0 | | 113, 139 |
| the same, 100,000 | 37786, 55123 | 3.4, 4.0 | | over 11,000 |

So a walk along links costs no more than in Rust, with the same check of each link. The ranks are what costs: an insertion in the middle moves every rank above it.

**Without ranks** the same blocks, changed by hand and **not proven**, take 2.4 to 4.4 ns for insert and remove at every length, 0.8 to 1.5 times Rust's time. That is what arrays that only the proof sees would give.
