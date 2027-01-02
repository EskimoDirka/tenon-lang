# Lists with numbers as links, 2027-01-02

`programs/list.tn` has a linked list in an array: `next[i]` is the node after `i`. For the proof there is a number per node that falls along the list and is 0 outside it, its rank. Ranks are a ghost (D171): they take no memory, and C does not see them. SPEC.md section 18 explains the pattern, D168 the choice.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds): `list_has` returns 1 exactly if a node of the list has the key. `list_push`, `list_insert_after` and `list_remove_after` change exactly the links that their `give` lines name, and the list is one again afterwards. All four blocks take about 7 s to check.
- **Proven with Z3 and its usual seed:** the search in an ordered tree, `samples/tree_has.tn`.
- **Tested:** 300,000 random steps against the same list in Rust and 200,000 in C (`tests/list.c`). 17 planted mistakes are refused (`tests/list.rs`).
- **Assumed:** the first list. A C caller starts with `head` at `UINT64_MAX`, and changes `next` only through these blocks. Nothing checks that the ranks that one call leaves are those that the next one needs, or that a node to be added is not in the list yet, not even `TENON_CHECK`.
- **Not done:** no second agent has attacked the contracts. Fresh agents have written blocks for such lists (D170).

## Speed

`python3 bench/list/run.py`, one Intel Xeon at 2.1 GHz, best of 15 rounds, nanoseconds, two runs on 2027-01-02, the second on a quieter machine. "Rust" is safe Rust with the same array. "Boxes" is the usual `Option<Box<Node>>`. A search looks for a key that is not there.

| What | Tenon | Rust | Boxes | Tenon / Rust |
|---|---|---|---|---|
| search 10 nodes | 11.0, 9.3 | 11.6, 11.6 | 7.2, 7.3 | 0.95, 0.80 |
| search 1000 | 1603, 1608 | 1609, 1616 | 1660, 1729 | 1.00, 0.99 |
| search 1000, places at random | 1594, 1595 | 1594, 1629 | 2022, 2106 | 1.00, 0.98 |
| search 100,000 | 176963, 176205 | 178431, 181542 | 243489, 216831 | 0.99, 0.97 |
| search 100,000, places at random | 1586717, 1106188 | 1500166, 874886 | 5214916, 4260031 | 1.06, 1.26 |
| add at the front, any length | 1.9, 1.2 | 1.2, 0.9 | | 1.33 to 1.67 |
| insert in the middle and remove, 10 nodes | 3.9, 3.0 | 3.9, 3.0 | | 0.98, 1.00 |
| the same, 1000 | 3.9, 3.0 | 3.9, 3.1 | | 0.99 |
| the same, 100,000 | 3.9, 3.0 | 3.9, 3.0 | | 0.99, 1.00 |

So a walk along links costs about what it does in Rust, with the same check of each link. The fifth line depends on the cache and varies most: seven runs gave 0.95 to 1.26.

**With the ranks in memory,** as on the morning of that day (D168), insert and remove took 10.9 ns at 10 nodes, 341 at 1000 and 37,786 at 100,000, because each insertion moved all ranks above it. Searching and adding at the front took the same time as now. The figure of 5.4 to 5.9 ns at 100,000 nodes in `evidence/ghosts/README.md` came from the benchmark, which timed only 29 steps there; now it times 100,000.
