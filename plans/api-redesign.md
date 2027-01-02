# API redesign for 0.3.0

Status: decided and implemented, except for the port of `astro_utils`, the documentation and the release. The steps are
in the numbered files, listed in [README.md](README.md).

## Summary

Keep the idea of the crate: generated table definitions, a small query builder, one blocking request. Change
how a column is represented. Today a column is an enum variant that knows only its name. It should be a typed
constant that knows its name, its table and its value type. Most of the other improvements follow from that.

```rust
use gaia_access::gaiadr3::gaia_source as gs;

let stars = gs::query()
    .select((gs::DESIGNATION.required(), gs::RA.required(), gs::TEFF_GSPPHOT))
    .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
    .top(3)
    .fetch()?;

for star in stars {
    let name: &str = star.get(gs::DESIGNATION);
    let ra: f64 = star.get(gs::RA);
    let temperature: Option<f32> = star.get(gs::TEFF_GSPPHOT);
}
```

## What is wrong today

### Wrong or missing data

1. **Results are silently cut off at 50,000 rows.** The archive has this hard limit and does not report reaching
   it: a query for 50,010 rows returned HTTP 200 with exactly 50,000. Anonymous asynchronous jobs are cut off
   at the same number.
   `astro_utils::fetch_brightest_stars(11.)` is affected. At least three of its magnitude steps match 72,000 to
   78,000 stars each, so elenath's "Gaia Measurement (loads)" is missing stars.
2. **Large integers lose precision**, because every number becomes an `f64`. `astro_utils` builds the names of
   simulated stars from `source_id` this way, so those names can be wrong.
3. **Boolean and array columns make the whole query fail.** There are 228 scalar boolean columns and 357
   non-text array columns, 201 of the latter in DR4.
4. **Responses over 10 MB fail**, because that is ureq's default for `read_to_string`.

### Type safety that is only apparent

5. Schema, table and columns are independent type parameters. This compiles, although it mixes three tables
   from two releases:

   ```rust
   GaiaQueryBuilder::new(gaiadr3, ap_class) // ap_class is a DR4 table
       .select(vec![gaia_universe_model::Col::barycentric_distance])
   // SELECT barycentric_distance FROM gaiadr3.ap_class
   ```

6. A query without `select` compiles and sends `SELECT  FROM …`. A `NaN` threshold sends `< NaN`.
7. The user must know each column's type and pick `get_float` or `get_string`. A wrong pick gives `None`, the
   same as missing data. The archive publishes every type, but the generator discards it, along with the units.

### Inconvenient to use

8. Reading one value takes `get_float(map.get(&Col::ra)?)?`. `astro_utils` has 13 small functions for this, and
   each row allocates a `HashMap`.
9. Conditions accept only `f64`, with no equality, null check or `OR`. A star cannot be looked up by
   `source_id`.
10. `GaiaError` implements neither `Display` nor `std::error::Error`. When the archive rejects a query, its
    explanation (`Unknown column "nonsense"`) is thrown away.
11. `GaiaError` exposes `ureq::Error`, which is why changing the HTTP crate was a breaking change in 0.2.0.
12. The traits are private but appear in public signatures, so users cannot write functions generic over them.
13. Endpoint and timeout are fixed, and there is no way to send ADQL that the builder cannot express.

## Proposed design

### Generated code

One module per table, containing a marker type, a `query()` function, and a constant and a type per column:

```rust
pub mod gaia_source {
    pub struct Table;
    pub fn query() -> Query<Table, ()> { … }

    /// Right ascension
    ///
    /// Unit: deg
    ///
    /// Type: `f64`
    pub const RA: Column<Ra> = Column::new();

    /// Identifies the column `RA`.
    pub enum Ra {}

    impl ColumnSpec for Ra {
        type Table = Table;
        type Value = f64;
        const NAME: &'static str = "ra";
    }
}
```

- **Every column has a type of its own**, so that the compiler can tell `RA` and `DEC` apart when a row is read. It is
  an enum without variants, because it then cannot be confused with the constant, and columns such as `g` need the same
  name for both.

- **Upper case** is idiomatic and removes the lint exceptions and the special names (`type_col`). Lower-case
  constants would also break `let ra = …` for anyone who glob-imports a module.
- **Value types are exactly the archive's**, with no implicit conversion: `long` is `i64`, `int` is `i32`, `short`
  is `i16`, `unsignedByte` is `u8`, `double` is `f64`, `float` is `f32`, `boolean` is `bool`, `char` is `String`.
  Arrays are `Vec` of these, including two DR4 columns that are arrays of text. A value that does
  not fit its type is an error, never rounded or wrapped.
- **Types come from `tap_schema.columns`.** `tables.xml` does not mark arrays: it lists them as plain `float`.
- **The `data` module goes away**: `gaia_access::gaiadr3::…` instead of `gaia_access::data::gaiadr3::…`.
- **One feature per schema**, as already planned. `job_upload` and `tap_upload` have no tables and are dropped,
  which leaves 10 features.
- **`strum` goes away**, and so do the generated `collect_known` functions and `xmltree`. The weekly workflow
  already detects differences from the archive.

### Selecting and reading

- `select` takes a column or a tuple of columns. The result consists of `Row`s of this selection.
- `row.get(gs::RA)` reads a value. Columns cannot be swapped, and the order and nesting of the selection do not matter.
  Reading a column that was not selected, or was selected twice, does not compile.
- A column yields `Option<T>`, because the archive does not say which columns can be null.
- `.required()` yields `T`, and a null becomes an error naming the column. This is the distinction
  `astro_utils` makes by hand today.
- `get` returns numbers and booleans by value, so they need no `*`. It lends text as `&str` and arrays as slices, so
  nothing is copied unless the user asks for it.
- Tuples can be nested for long selections. `fetch` is only available after `select`.
- Functions that take rows name their type: `Row<(Required<gs::Ra>, Column<gs::TeffGspphot>)>`.
- Tests can build rows without the archive: `Row::from((gs::RA.required().with(1.0), gs::TEFF_GSPPHOT.with(None)))`.
  Every value is named by its column, because a plain tuple of values would allow swapping `RA` and `DEC`. `with` takes
  what `get` returns, and returns a row of this one column, so no further types are needed.

### Conditions

- Methods on columns: `lt`, `le`, `gt`, `ge`, `eq`, `ne`, `between`, `is_null`, `is_not_null`.
- Conditions combine with `.and()` and `.or()`. Repeated `.filter()` calls are joined with `AND`, as today.
- Values must have exactly the column's type. Plain literals just work: `PHOT_G_MEAN_MAG.lt(5.0)` infers `f32`. An
  `f64` variable needs a visible `as f32`. Text columns take `&str`, which is escaped. Non-finite numbers are
  rejected before sending.
- `Condition` is an opaque struct, so new kinds can be added without a breaking change.

### Sending

- `Query` only describes a query. `to_adql()` shows it, and `fetch()` sends it with default settings.
- `Client` holds endpoint, timeout, size limit and retries: `client.fetch(&query)`. Requests use POST, so long queries
  do not run into URL limits.
- `client.fetch_adql("…")` takes any ADQL and returns column names and untyped values. It covers joins, sky regions and
  aggregates until the builder does. It does not interpret the query, so 50,000 rows are always reported as
  truncated, even with `TOP 50000`.
- `count()` returns the number of rows of a query, also of one without a selection. `.top(n)` limits it, so that it always
  is the number of rows that `fetch_batched` returns. `SELECT TOP n COUNT(*)` would ignore `n`.
- A timeout and an answer above the size limit are `Error::Http`. `HttpError::is_timeout()` and `is_too_large()` tell
  them apart, because repeating the request only helps with the former.
- `client.retry(10, Duration::from_secs(20))` repeats each request while the archive answers HTTP 503, 429 or 408, in
  all methods that send. The archive answers 408 ("Job timeout/aborted.") when it stops a query, often because it is
  busy. Other errors are not repeated, such as the timeout of the client: ten of them would take 100 minutes. It is off
  by default, because a plain `fetch()` should not block for minutes without a visible reason.
- The crate stays blocking.

### More than 50,000 rows

`fetch()` sends one request. If the limit was reached, a second one counts the rows, and the result is
`Error::Truncated` if there are more. For larger results there is
`fetch_batched`, which takes an integer column to page by:

```rust
for batch in query.fetch_batched(gs::SOURCE_ID) {
    for star in batch? { … }
}
```

- It returns `Batches`, an iterator of `Result<Vec<Row>, Error>` that owns copies of the client and the query. Each
  batch is a request of its own, so memory use stays bounded and the caller can show progress or stop early.
- Each request sorts by the key and continues after the last key seen (`WHERE source_id > … ORDER BY source_id`).
  The key is always added to the request, even if it is selected as well, but does not appear in the rows.
- After an error that can go away, calling `next()` again repeats the same batch. The archive often answers HTTP 503
  when busy, and a long download should not have to start over. `Client::retry` does this without a loop.
- An error that does not go away, such as a rejected query, is returned once and ends the iterator. Otherwise, a loop
  that skips errors would never end. Setting another `batch_size` lets it go on.
- `.top(n)` limits the total over all batches.
- `.batch_size(n)` on the iterator requests fewer rows at a time, for very wide rows. An impossible size is an
  `Error::InvalidQuery` when the iterator is used, because the crate must not panic.
- The key does not have to be unique. If a batch is full, the rows sharing its last key are held back and
  requested again with the next batch, unless `top` ends there. If a single key fills a whole batch, the result is
  `Error::Truncated`.
- Rows whose key is null are requested separately at the end, so they are not lost. If they fill a whole batch, the
  result is `Error::Truncated` as well.
- At the end, the returned rows are compared with `count()`, unless `top` was reached. If some are missing, the last
  item is an `Error::Incomplete`. This reveals a server with a lower limit, whose batches look like the last one.
- Batches are never empty. An answer that is not sorted or has other rows than requested is an `Error::InvalidResponse`.

**Why the user names the key:** the archive does not reliably publish which column identifies a row. Its
`primary` flag is also set on columns such as `unreliable_astrometry`.

**Why `fetch()` does not batch by itself:** a forgotten filter on a table with over a billion rows would start
tens of thousands of requests. The error message should point to `fetch_batched`.

**Why not `OFFSET`:** it works, but the archive has to sort and skip all earlier rows for every batch.

### Errors

```rust
#[non_exhaustive]
pub enum Error {
    InvalidQuery(String),                      // e.g. a NaN threshold
    Http(HttpError),                           // opaque, hides ureq
    Service { status: u16, message: String },  // the archive's own explanation
    Truncated { limit: usize },                // more than 50,000 rows
    Incomplete { expected: u64, received: u64 }, // batches ended too early
    InvalidResponse(String),                   // not the expected JSON structure
    Decode { column: String, message: String },
}
```

It implements `Display` and `std::error::Error`. `Truncated` is an error, not a flag, because incomplete data
that looks complete is the worst outcome. A query with `.top(n)` up to the limit never triggers it. A result of
exactly 50,000 rows is only reported by `fetch_adql`, which cannot count them.

### Tests

Rendering, decoding and errors are tested offline with recorded responses. A few live tests remain, marked
`#[ignore]`. Doc examples that need the network become `no_run`. An overloaded archive then no longer breaks CI.

## Evidence

A prototype generated from the current `tables.xml` contains all 12,073 columns as typed constants, plus tuple
selection, conditions and decoding.

- The library builds in 0.45 s (debug) and 3.5 s (release) with every schema enabled.
- Selecting a DR4 column from a DR3 table, or comparing a text column with a number, does not compile.
- A `source_id` of `54084976970554113` survives decoding exactly.
- `f32` values survive the path from JSON text over `f64` to `f32` unchanged (4.3 million sampled values).

With the finished crate, `fetch_batched` returned all 174,390 stars of DR4 brighter than magnitude 9, as many as
`COUNT(*)` reports and without duplicates. Each of the four batches took 19 to 27 s.

## Considered and rejected

- **Extending the current design** (new cell variants, `get_int`, `get_bool`). It is less work and fixes
  precision and booleans, but not items 5 to 8. Fixing those later means another breaking release.
- **A struct per table with all fields.** `gaia_source` has over 100 columns and queries usually need five.
- **Tuples as rows.** Swapping two columns of the same type, such as `RA` and `DEC`, would compile.
- **A macro for row structs.** A derive macro needs a second crate, and both kinds are harder to understand than `get`.
  One can be added later.
- **A closure that builds a struct and also determines the columns**, `.select(|row| Star { ra: row.get(gs::RA) })`. It
  names each column only once, but has to be called with invented values to find the columns. A closure that depends on
  the values would then compile and fail when it runs.
- **Async Rust.** No known user needs it, and it would add dependencies.

## Can follow later without a breaking change

See [future-ideas.md](future-ideas.md).

## Decided

1. Columns are typed constants, each with a type of its own. Rows are read by column.
2. Value types are exactly the archive's, without implicit conversions.
3. Truncated results are never returned silently.
4. `fetch_batched` is part of 0.3.0.
