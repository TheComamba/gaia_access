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

Ideas for later releases are collected in [future-ideas.md](future-ideas.md). They are not part of this work.
Flaws found along the way but not fixed are listed in [known_flaws.md](known_flaws.md).

## Context

**Core types**

- Everything is re-exported at the crate root from private modules: `Table`, `Column`, `ColumnSpec`,
  `Required`, `Value`, `Comparable`, `Ordered`, `Integer`, `Selection`, `Row`, `Contains`, `Condition`, `Query`, `Client`,
  `Batches`, `UntypedRows`, `UntypedValue`, `Error`, `HttpError`.
- [row.rs](../src/row.rs) finds a column in a selection at compile time: `Contains<C, I>` has one implementation for each
  position in a tuple, and the compiler infers the position `I`.
- [doc_tables.rs](../src/doc_tables.rs) is not a module of the crate. The examples in the documentation include it,
  because they have to work without any feature.
- [client.rs](../src/client.rs) is the only file that sends requests. `Client::send(adql)` sends one, repeats it
  as set by `Client::retry`, and returns the parsed `Response`, without checking for truncation. `check_complete` does
  that, and its callers decide when.
- `Response::into_values(&selection)` and `Response::into_untyped_rows()` in [response.rs](../src/response.rs) decode it.
- [batches.rs](../src/batches.rs) holds `Batches`, the iterator of `fetch_batched`. Its state changes only when
  a request succeeds.
- A timeout and an answer above the size limit are an `Error::Http`. Its type `HttpError` is opaque, but
  `is_timeout()` and `is_too_large()` tell them apart.

**Generated code**

- [scripts/generate_code.py](../scripts/generate_code.py) joins the archive's `tables.xml` (names, descriptions,
  units) with `tap_schema.columns` (types) and generates everything in `src/data/`, plus the features between
  `# begin generated` and `# end generated` in [Cargo.toml](../Cargo.toml).
  [scripts/generate_code.sh](../scripts/generate_code.sh) wraps it: it sets up a Python venv, runs the script and
  then `cargo fmt`.
- It writes nothing before all data is downloaded and checked. It stops on columns that are in only one source, on
  unknown types, and on names that are not valid or not unique in Rust. HTTP 503 and connection failures are retried
  for about ten minutes.
- All 12,073 columns of 368 tables are generated, one file per table: `src/data/<schema>/<table>.rs` with the marker
  `Table`, `query()`, and one constant and one type per column. Everything is sorted by name, so the order in which the archive
  answers does not matter.
- `mod data` is private, and `src/lib.rs` re-exports its schemas: `gaia_access::gaiadr3::gaia_source::RA`.
- Descriptions are shown literally, without interpreting their LaTeX or HTML. Only URLs and lists are formatted.
- [check_for_updates.yml](../.github/workflows/check_for_updates.yml) runs the generator weekly and fails if
  that changes any file, so the committed output must always match the generator.

**Features**

- There are 10, one per schema with tables: `external`, `gaiadr1`, `gaiadr2`, `gaiadr3`, `gaiadr4`, `gaiaedr3`,
  `gaiafpr`, `public`, `tap_config`, `tap_schema`. `job_upload` and `tap_upload` have no tables and are skipped.
- crates.io [limits new versions to 300](https://doc.rust-lang.org/cargo/reference/features.html).

**The archive**

- The query endpoint is `https://gea.esac.esa.int/tap-server/tap/sync`. It accepts GET and POST.
- `tables.xml` and `tap_schema.columns` both list 12,073 columns. Only the latter has a usable `arraysize`:
  - `*` on a type other than `char` is an array (357 columns).
  - `50x*` on `char` is an array of strings (2 columns, both named `original_solution_types`, in DR4).
  - Any other value on `char` is plain text.
- The column names `size`, `key` and `value` contain double quotes in both sources and need them in ADQL.
  `type` does not.
- `tap/capabilities` publishes the limit of 50,000 rows as `outputLimit`.
- JSON responses are `{"metadata": […], "data": [[…], …]}`. Booleans are bare `true` and `false`, arrays are
  nested JSON arrays, and missing values are `null`. `ucd` and `description` can be null in the metadata.
- The metadata has `datatype` and `arraysize` like `tap_schema.columns`, so an array of `long` has the type `long`.
  Expressions without an alias have names such as `COUNT_ALL`, `MAX` and `+`.
- The `SUM` of a `long` column is a `double` and not exact: `9007199254740993` becomes `9.007199254740992E15`.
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
- The archive compares `float` columns as `double`. `phot_g_mean_mag = 2.5482864` misses the row for which it
  sends that value, `= 2.5482864379882812` finds it.
- `BETWEEN … AND 1e300` is rejected, because `1e300` is taken for a column name. `1.0e300` is accepted.
- Selecting the same column twice returns it twice, also with `ORDER BY` on it. Quoted names work in `ORDER BY`.
- Asking for the rows of `gaia_source` whose `source_id` is null, of which there are none, took 1 to 15 s, in DR3
  and DR4 and with more or less selective other conditions. Trivial queries such as `SELECT TOP 1 source_id` took as
  long.
- ADQL compares booleans as `has_rvs = 'true'`. A bare `true` is rejected.
- A rejected query returns HTTP 400 with a VOTable whose `<INFO name="QUERY_STATUS" value="ERROR">` holds the
  explanation, after repeating the whole query. A query that fails while running returns HTTP 500 in the same form. An
  overloaded archive returns HTTP 503 with an HTML page whose `<b>Message: </b>` holds it.
- Results stop at 50,000 rows without notice.

**Users of this crate**

- `astro_utils` (`../../astro_utils`, a separate repository) is the only known user. It uses `gaia_source` and
  `gaia_universe_model` from DR3, in `src/stars/gaia/` and `src/error.rs`. `elenath` uses it through
  `astro_utils`.

**Tests and release**

- [test_server.rs](../src/test_server.rs) is a local HTTP server for unit tests. It gives prepared answers, one per
  request, or computes them from the ADQL, and records the requests. [tests/live.rs](../tests/live.rs) holds all live
  tests. Unit tests ignore the proxy of the environment, so live tests do not belong there.
- [scripts/test.sh](../scripts/test.sh) runs all tests with all features, including ignored ones. CI does not use it.
- [tests.yml](../.github/workflows/tests.yml) runs the offline tests on three operating systems. Its separate job
  `liveTests` runs only the ignored tests and may fail without failing the workflow, so look at its result yourself.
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
- ureq follows most redirects of a POST as a GET without the body, so the query would be lost. The archive answers a
  GET without parameters with HTTP 200. `Client` therefore reports redirects as errors.
- `cargo test` does not notice that `Cargo.toml` allows a dependency version that is too old. Check the lowest one with
  `cargo update -p <name> --precise <version>`.
- `serde_json` needs its feature `float_roundtrip`, otherwise the last digit of a decoded number can be wrong.
- Methods of a sealed trait cannot return an associated type of the public trait that extends it. The internal
  methods of `Contains` and `Comparable` are therefore `#[doc(hidden)]` in the public traits.
- Stable `rustdoc` does not check the error codes of `compile_fail` tests. Check them with
  `RUSTC_BOOTSTRAP=1 cargo test --doc`.
- Descriptions from the archive contain indented lines, brackets, HTML and bare URLs. Unescaped, rustdoc warns about
  them or runs them as code examples, so `escape_markdown` in the generator has to cover any new text.
- To prove that tests need no network, build them first, then run
  `unshare -rn sh -c 'ip link set lo up && cargo test --offline --all-features'`. Without the `ip` command, tests
  cannot reach a local server either.
- `Batches` repeats temporary errors forever. Tests must not `collect` or `count` its results without a limit, or a bug makes them
  hang instead of fail.
- `cargo clippy` and `cargo test` only see the generated modules with `--all-features`.
