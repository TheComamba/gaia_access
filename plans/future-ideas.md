# Future ideas

Ideas for after 0.3.0. Nothing here is decided, and every idea can still be dismissed.

## Features

All of these are expected to fit in without a breaking change, but only a prototype can prove it. Until then,
`fetch_adql` covers everything except logging in, with untyped results and fewer than 50,000 rows.

- **`ORDER BY`.** Without it, `.top(n)` returns arbitrary matching rows, so "the 100 brightest stars" cannot be
  expressed.
- **Sky-region searches**, a very common way to query Gaia.
- **Typed joins.** They are more relevant in DR4, which spreads data over more tables. `Query`, `Condition` and
  `Selection` are each tied to a single table, so this is the idea most likely to need a breaking change.
- **Aggregates**, such as `MAX`, and `COUNT` for groups of rows. `Query::count` only counts all of them.
- **Rows with named fields.** Rows are tuples, so swapping two columns of the same type, such as `RA` and `DEC`, still
  compiles. Converting the tuple with a closure does not solve this, only binding each column to a field does. A
  `macro_rules!` macro may be enough, without the second crate that a derive macro needs.
- **Logging in to the archive**, which may raise the row limit (not checked).

## Path to 1.0.0

The next release is 0.3.0, because the API is new and has only one known user, and because the tables of DR4 may still
be corrected. Possible criteria for 1.0.0:

1. 0.3.x has been in use for a few months without needing a breaking change.
2. The weekly update workflow has reported no renamed, removed or retyped DR4 columns for a few months.
3. Each feature above is implemented, dismissed, or known to fit in later without a breaking change. For joins, that
   takes a prototype.
4. The crate's README says how changes in the archive affect the version number. The generated constants are public
   API, so a renamed, removed or retyped column is a breaking change.
