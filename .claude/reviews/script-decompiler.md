# Review: script decompiler

One review round at medium effort, on the full change. Upstream is vicerpf `src/decompile.rs` at commit `8f56fb0b`.

## Bugs, all fixed

Findings 1 to 3 and 5 to 10 were also wrong in upstream, so our text is no longer equal to upstream on purpose.

| # | Finding | Fix | Proof |
|---|---|---|---|
| 1 | A value read before a store showed the new value (a swap was lost) | Each expression knows what it reads. A statement that changes it first saves the old value in a temporary. Stack slots are written as if at once | `a_value_read_before_a_store_keeps_its_old_value`, `stack_slots_are_written_as_if_at_once` |
| 2 | `select` lost its result | Shared cause: unknown instructions were guessed from their stack change. All 35 guessed ones now have their real meaning, read from the interpreter. The guess is gone: an instruction without a known meaning makes its function a listing | `select_picks_one_of_two_values`, `instructions_read_as_the_interpreter_runs_them` |
| 3 | An `if` before a switch could vanish | It is only dropped when it tests the same value, and lets every case through | `a_condition_before_a_switch_is_kept_when_it_is_not_its_range_check` |
| 4 | The page could show another script's code | The list of scripts comes from the archive itself, not from the tree. A script that is not in the session starts a new one. The session stops after names are reloaded, not before | Browser check |
| 5 | A negative result count used all memory | The solver refuses it, and the writer stops | `a_result_of_less_than_nothing_is_not_taken` |
| 6 | One call was written twice | It gets a temporary first | `a_call_is_written_once` |
| 7 | The address of a far static showed a wrong static | Offset and `&` are right | `a_wide_static_address_keeps_its_offset` |
| 8 | `break` in a switch meant to leave the loop | It is a `goto` there | `a_switch_that_leaves_a_loop_does_not_say_break` |
| 9 | A call in a condition with nothing behind it vanished | It is written as a statement. A branch past the end of its function makes a listing | `a_call_is_written_once` |
| 10 | Unsigned compares looked signed | A `(uint)` or `(ulong)` cast says so | `unsigned_compares_say_so` |

Found while fixing:

* A value that a pointer fills must not be copied before the write. Test: `a_value_that_a_pointer_fills_is_not_copied_before`. When such a value and its pointer both go on to the next block (57 functions), the function is a listing.
* Whole numbers that were stored as floats showed as `8.7e-44f`. Test: `whole_numbers_do_not_read_as_tiny_floats`.

Found by the reviewer that confirmed the fixes, and fixed:

* Finding 3 was still open for two calls that read the same, `if (f() <= 1) switch (f())`. A condition with a call is never dropped now. Same test as finding 3.
* Finding 1 missed a sum made of a value that a pointer fills later. Same test as the pointer one.
* A copied cell of a longer value that a pointer fills cut that value loose from the pointer. Test: `a_copied_cell_of_a_filled_value_leaves_the_value_alone`.
* The export could read an archive twice when nested archives were in between. It now goes archive by archive.
* The export did not say when native names were missing. It is in the final message now.

## After the first commit

The user found many listings, mostly in `script.rpf`. Causes and fixes:

* `op504`, `op459`, `op401` and the vector instructions had no known meaning. They were read from the interpreter.
* Built-in methods: the executable registers their argument and result counts, with hashes of .NET names. `builtins.in` has them. This also gives real names.
* Virtual calls: each type states the counts of its methods. Compared with solving: 220 the same, 0 different. Arguments at 120,999 calls: all the same.
* Elements of struct arrays: the next instruction takes the whole element, so it says the size. Not used for calls, because one that gives nothing can have the same instruction after it.
* `op374` boxes a value where it is on the stack. Upstream read it as loading a struct.

Listings in the story package went from 7,712 to 2,134.

Later, an element size that is still open after solving is guessed: it is the size that every array write and every known element in the function agree on. This went from 2,134 to 994 listings, and no other function changed. For each size, the stack balance of its function gives the same one. Test: `an_element_of_unknown_size_is_as_big_as_the_others_in_its_function`.

## Risk

None open.

## Noise

None of the ten findings.

## Known limits, not bugs

* An element of an array of structs (`ldelem.n`) does not say its size. Where nothing around it says so either, and the function has no other array elements of one single size, the function is a listing.
* When a function takes the address of a local, everything after that local counts as changeable, because its size is not known. This can give a temporary that is not needed.
