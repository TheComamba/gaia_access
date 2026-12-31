# PR 1: New core types and generated tables, including DR4

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Branch: `preparing-dr-4`, which already contains the DR4 tables in the old design.

Replaces the old API with typed columns and regenerates all tables to match. The core types and the generator belong
in one PR, because the crate has no tables in between. Sending queries follows in PR 2, so do not publish from `main`
until PR 4.

Use one commit for the core types and one for the generator with its output. Reviewers can skip `src/data/`.

## Steps

### 1. Check how the archive writes NaN — closed

### 2. Write the core types — closed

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
