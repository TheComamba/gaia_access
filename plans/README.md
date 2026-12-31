# Gaia DR4 support, API redesign and release 0.3.0

> Working with these plans: execute the PRs in order, and the steps within each in order, one at a time. Mark a step
> `in progress` when starting and `closed` when done and verified. When closing a step, collapse it to its heading
> only: first move anything still worth knowing (facts about the code as it now is, decisions, pitfalls) into Context
> or Lessons Learned below, then delete the step's body. Keep the plans current: replace information that turned out
> wrong or outdated instead of appending to it, and remove what is no longer relevant. No history, no logs. Record
> insights a later step or session needs under Lessons Learned. If a step proves too large, split it.

## Goal

Release `gaia_access` 0.3.0 on crates.io with working Gaia DR4 support and a redesigned API. The design, its
reasons and the rejected alternatives are in [api-redesign.md](api-redesign.md). Read it before starting a step:
the steps refer to it and do not repeat it.

## Pull requests

1. [New core types and generated tables, including DR4](1-core-types-and-generator.md)
2. [Sending queries](2-client-and-batches.md)
3. [Port `astro_utils`](3-astro-utils-port.md)
4. [Documentation and release 0.3.0](4-docs-and-release.md)

## Context

**Generated code**

- [scripts/generate_code.py](../scripts/generate_code.py) downloads the archive's table list and generates
  everything in `src/data/`, plus the features between `# begin generated` and `# end generated` in
  [Cargo.toml](../Cargo.toml). [scripts/generate_code.sh](../scripts/generate_code.sh) wraps it: it sets up a
  Python venv, runs the script and then `cargo fmt`.
- The generated code for all 120 DR4 tables is committed in `src/data/gaiadr4/`, still in the old design.
- [check_for_updates.yml](../.github/workflows/check_for_updates.yml) runs the generator weekly and fails if
  that changes any file, so the committed output must always match the generator.

**Features**

- The crate has 380 features. crates.io
  [limits new versions to 300](https://doc.rust-lang.org/cargo/reference/features.html).
- The new design has 10, one per schema with tables: `external`, `gaiadr1`, `gaiadr2`, `gaiadr3`, `gaiadr4`,
  `gaiaedr3`, `gaiafpr`, `public`, `tap_config`, `tap_schema`. `job_upload` and `tap_upload` have no tables.

**The archive**

- The query endpoint is `https://gea.esac.esa.int/tap-server/tap/sync`. It accepts GET and POST.
- `tables.xml` and `tap_schema.columns` both list 12,073 columns. Only the latter has a usable `arraysize`:
  - `*` on a type other than `char` is an array (357 columns).
  - `50x*` on `char` is an array of strings (2 columns, both named `original_solution_types`, in DR4).
  - Any other value on `char` is plain text.
- The column names `size`, `key` and `value` contain double quotes in both sources and need them in ADQL.
  `type` does not.
- JSON responses are `{"metadata": […], "data": [[…], …]}`. Booleans are bare `true` and `false`, arrays are
  nested JSON arrays, and missing values are `null`. `ucd` and `description` can be null in the metadata.
- JSON responses are not always valid JSON, because non-finite numbers are bare tokens:
  - A `NaN` in an array is a bare `NaN`, for both `float` and `double`. This is common: `SELECT TOP 200
    fund_freq1_harmonic_ampl_g FROM gaiadr3.vari_cepheid` returns `[[0.18879923, …, NaN, NaN]]`.
  - A scalar `NaN` is `null`, so it cannot be told apart from a missing value. Seen only with
    `CAST('NaN' AS REAL)` and `DOUBLE PRECISION`; no stored scalar `NaN` was found in a dozen columns.
  - A scalar infinity is a bare `Infinity` or `-Infinity`. Also seen only with `CAST` and `POWER(10.0, 400)`,
    not in stored data. Infinities in arrays were not seen.
- Elements of `long` arrays are strings (`["2206764715068082305", …]`), while scalar `long` values are numbers.
  Elements of all other numeric and boolean arrays are bare, those of text arrays are strings.
- An array column can be `null` although the query says `IS NOT NULL`. A `null` inside an array was not seen.
- ADQL compares booleans as `has_rvs = 'true'`. A bare `true` is rejected.
- A rejected query returns HTTP 400 with a VOTable whose `<INFO name="QUERY_STATUS" value="ERROR">` holds the
  explanation. An overloaded archive returns HTTP 503 with an HTML page whose `<b>Message: </b>` holds it.
- Results stop at 50,000 rows without notice.

**Users of this crate**

- `astro_utils` (`../../astro_utils`, a separate repository) is the only known user. It uses `gaia_source` and
  `gaia_universe_model` from DR3, in `src/stars/gaia/` and `src/error.rs`. `elenath` uses it through
  `astro_utils`.

**Tests and release**

- [scripts/test.sh](../scripts/test.sh) runs all tests with all features, including ignored ones. CI runs it on
  three operating systems.
- [scripts/publish.sh](../scripts/publish.sh) calls `cargo release` without a level, which publishes the
  version exactly as it is in `Cargo.toml`, including a `-pre` suffix. It also pushes the current branch and
  a `v<version>` tag, and refuses to run with uncommitted or untracked files.

## Rules

- Never edit `src/data/` or the generated part of `Cargo.toml` by hand. Change the generator and rerun it.
- Keep all breaking changes in this one release.
- Every public item needs a doc comment (`#![warn(missing_docs)]`).
- No implicit numeric conversions, and no silently missing rows or values.
- No type from `ureq` or `serde_json` in the public API.
- Tests run offline unless a step says otherwise. Live tests are marked `#[ignore]`.
- Check for an HTTP 503 before treating a failed live test as a bug.
- Commit generated changes together with the generator change that caused them.

## Lessons Learned

- `serde_json` rejects bare `NaN` and `Infinity`, and with them the whole response. They have to be handled
  before or during parsing, without touching the same words inside text values.
- The archive often answers HTTP 503 for minutes at a time. Repeating the query after about 20 s usually works.
