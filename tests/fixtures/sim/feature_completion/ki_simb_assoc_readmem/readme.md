# simb-assoc-readmem: associative arrays in a B+ tree, block-read `$readmem`

Reduced cases run by `tests/sim_feature_completion/ki_simb_assoc_readmem.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

Associative arrays now keep their entries in a B+ tree
(`src/sim/rt/container/assoc_tree.c`) instead of one sorted block, and
`$readmemb`/`$readmemh` read a file in blocks and build each word once
(`src/sim/rt/scheduler/memory_io.c`). Both fixtures passed before the change
too; they pin down the behaviour the new structures must keep.

## Edits during traversals (`assoc_traversal_edits`)

`first`/`next` and `last`/`prev` loops delete the current key, delete the key
after it, and insert keys ahead of and behind the traversal, on a small int
array, a 20000-entry int array filled in a scattered order (several tree
levels, nodes merged and split while traversing), string keys (the empty
string included), 100-bit keys and signed 64-bit keys spread over the whole
range. `next` and `prev` start from deleted keys, absent keys and keys past
both ends; the arrays are drained to empty by traversal.

7.8 (L8627-8628): "The associative array maintains the entries that have been
assigned values and their relative order according to the index data type."

7.9.2 (L8789-8790): "If the index is specified, then the delete() method
removes the entry at the specified index. If the entry to be deleted does not
exist, the method issues no warning."

7.9.6 (L8879-8882): "The next() method finds the smallest index whose value is
greater than the given index argument. If there is a next entry, the index
variable is assigned the index of the next entry, and the function returns 1.
Otherwise, the index is unchanged, and the function returns 0."

7.9.7 (L8899-8901): "The prev() function finds the largest index whose value
is smaller than the given index argument. If there is a previous entry, the
index variable is assigned the index of the previous entry, and the function
returns 1. Otherwise, the index is unchanged, and the function returns 0."

A `foreach` over an array it changes is not exercised: 12.7.3 leaves it
undefined.

## Words with separators, X/Z digits and comments (`readmem_digits_comments`)

The model writes its memory files, then loads them: hexadecimal words with
`_` separators, X and Z digits, line and block comments (one spanning lines)
and `@` addresses into the range 2 to 9 of a 16-bit memory, the same file into
a two-state memory (X/Z read as 0), binary words with a leading X digit, and
100-bit words of 25, 2 and 1 digits with leading X, Z and known digits. A
20000-word file of about 180 KiB with comments and addresses between words
crosses the boundaries of the 64 KiB read blocks.

21.4 (L37268-37271): "The text file to be read shall contain only the
following: White space (spaces, newlines, tabs, and formfeeds); Comments (both
types of comment are allowed); Binary or hexadecimal numbers"

21.4 (L37273-37276): "The numbers shall have neither the length nor the base
format specified. For $readmemb, each number shall be binary. For $readmemh,
the numbers shall be hexadecimal. The unknown value (x or X), the
high-impedance value (z or Z), and the underscore ( _ ) can be used in
specifying a number as in a SystemVerilog source description. White space
and/or comments shall be used to separate the numbers."

21.4 (L37280): "As the file is read, each number encountered is assigned to a
successive word element of the memory."

21.4 (L37299-37301): "As many address specifications as needed within the
data file can be used. When the system task encounters an address
specification, it loads subsequent data starting at that memory address."

21.4 (L37310-37313): "If both start and finish addresses are specified as
arguments to the task, then loading shall begin at the start address and
shall continue toward the finish address."
