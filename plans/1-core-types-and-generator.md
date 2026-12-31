# PR 1: New core types and generated tables, including DR4

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Branch: `preparing-dr-4`, which already contains the DR4 tables in the old design.

Replaces the old API with typed columns and regenerates all tables to match. The core types and the generator belong
in one PR, because the crate has no tables in between. Sending queries follows in PR 2, so do not publish from `main`
until PR 4.

Use one commit for the core types and one for the generator with its output. Reviewers can skip `src/data/`.

## Steps

### 1. Check how the archive writes NaN — open

A `NaN` in a float column may arrive as `null`, as a string or as bare `NaN`. The last is not valid JSON, so
`serde_json` would reject the whole response. Find this out first, because it affects how decoding is written. Find
a column that contains a `NaN` and look at the raw response, for example with `curl`. Record the result under
Context in [README.md](README.md).

Verify: the raw form is recorded, or the lack of such a column is.

### 2. Write the core types — open

Replace the old API with the types that describe and decode a query, without any network code:

- The `Table` trait, `Column<T, V>`, `.required()`, and selections of a single column or a tuple of up to 16,
  which can be nested.
- `Condition<T>` and the condition methods on columns.
- `Query<T, S>` with `select`, `filter`, `top` and `to_adql`.
- Decoding of a JSON response into rows. Integers are range-checked. If the archive does not write `NaN` as `null`,
  it is decoded as `NaN`.
- `Error` as in the proposal, with `Display` and `std::error::Error`.

Delete `src/condition.rs`, `src/query.rs`, `src/result.rs`, `src/traits.rs` and `src/test_completeness.rs` as far
as they are not reused. Take `mod data` and the crate-level example out of `src/lib.rs`: the generated code does
not fit the new types until the generator is rewritten in the next step.

Verify with a small table defined in the tests:

- ADQL rendering, including `AND`/`OR` nesting, quotes in text, booleans, and a rejected `NaN`.
- Decoding of every value type, arrays, nulls, `NaN` in the form the archive sends it, and `54084976970554113` as an
  exact `i64`.
- Errors for a null in a required column, an out-of-range integer and a wrong type, each naming the column.
- `compile_fail` doctests for a column of another table and for a value of the wrong type.

### 3. Rewrite the generator — open

In `scripts/generate_code.py`:

- Also download `table_name, column_name, datatype, arraysize` from `tap_schema.columns`, and join it with
  `tables.xml`. Stop with an error if a column is in only one of them, or if a type is unknown.
- Retry both downloads on HTTP 503, so the weekly workflow does not fail because the archive is busy.
- Generate modules as described in the proposal, with the unit in each column's doc comment. Write one file per
  table (`<schema>/<table>.rs`), and skip schemas without tables.
- Write the features as `<schema> = []`.

Then run `./scripts/generate_code.sh`, restore `mod data` in `src/lib.rs` as a private module, and re-export the
schemas at the crate root. Remove `strum` and `xmltree` from `Cargo.toml`.

Verify: `Cargo.toml` contains exactly the 10 features listed under Context, `cargo check --features <schema>`
passes for each on its own, `cargo doc --all-features` shows no warnings, a second generator run changes nothing,
and the number of generated columns equals the number in `tap_schema.columns`.
