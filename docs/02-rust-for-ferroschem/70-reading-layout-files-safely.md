# Chapter 70: Reading Layout Files Safely

Code: `crates/layout-view`. Decision: [ADR 0020](../../plan/adr/0020-layout-view-and-verify-crates.md).
Background: [Layout and Physical Verification](../01-eda-and-xschem/06-layout-and-physical-verification.md).

## 1. Records that borrow

GDSII is a chain of records: a 2-byte length, a type, a data type, then data. `Records::expect_next`
(`gds/record.rs`) returns

```rust
struct Record<'a> { kind: u8, data: &'a [u8], offset: usize }
```

`data` is a *slice* of the file's bytes, not a copy. The lifetime `'a` says "this record cannot outlive the
bytes", so the compiler rejects code that would keep a record after the file is gone. Every number is read
with `get(..)`, which returns an `Option`, so a short record becomes an error with its byte position and
never a crash.

## 2. Numbers from before IEEE

GDSII stores real numbers with a base-16 exponent. `Record::real` rebuilds them by hand. 1 nm then reads as
0.0009999999999999998 um, so the reader rounds the unit once, instead of every place that compares sizes.

Turns by 90 degrees get exact sine and cosine values in `Transform::gds`. `sin(180 degrees)` is not exactly
0 in floating point, and the error would show in bounding boxes.

## 3. No recursion

"The box of a cell is the box of its shapes and of its children" asks for a recursive function. A file can
nest cells 50,000 levels deep, and each level would use the program's stack until it overflows, which Rust
cannot catch. `Hierarchy::children_first` (`hier.rs`) keeps its own stack in a `Vec` on the heap.

Each cell is measured **once**, children first. Counts are then multiplied by the number of copies. Eight
nested arrays of 10,000 by 10,000 describe 10^64 shapes, so the sums use `saturating_mul` and
`saturating_add`: they stop at the largest number instead of wrapping around to a small wrong one.

A cell that contains itself is found when the walk meets a cell that is still open. That one reference is
left out and reported.

## 4. Drawing only what shows

`build_display` (`display.rs`) skips every copy outside the view. For a regular array it calculates which
rows and columns can be visible (`span`) instead of testing a billion copies. Cells below two pixels become
one box. A limit on the work sets `truncated`, so a picture never claims to be complete when it is not.

## 5. A cut file is an error

A killed tool or a full disk leaves half a file. All readers insist on the closing mark (`ENDLIB`,
`<< end >>`, `</report-database>`). The tests cut each format at **every** position and expect an error
every time. For the marker database this matters most: half a DRC report has fewer violations.

## 6. Checked against KLayout

Every cell's box and shape count was compared with KLayout's for all 430 GDSII files of the Sky130A,
IHP SG13G2 and GF180MCU D PDKs, without a difference.
