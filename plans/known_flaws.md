# Known flaws

Flaws found while working on the plans and not fixed there. Remove an entry when it is fixed.

- **The crate's README is wrong about `cargo test`.** [README.md](../README.md), under development, says that it fails
  without features. It passes, but skips `tests/generated_tables.rs` and everything else that needs a table, so a
  contributor can believe that everything was tested.
- **The weekly update check names a wrong path.** When it fails,
  [check_for_updates.yml](../.github/workflows/check_for_updates.yml) asks to run `./generate_code.sh`. The script is
  `./scripts/generate_code.sh`.
- **The row limit is hard-coded.** `Client` recognises truncated results by the archive's limit of 50,000 rows. If the
  archive lowers it, or `Client::endpoint` names a server with a lower one, truncated results of `fetch` and `fetch_adql`
  look complete again. `fetch_batched` counts the rows at the end and returns an `Error::Incomplete`. `fetch` does not,
  because that would double the number of requests. Comparing the number of rows with `Query::count` reveals it.
- **`fetch_adql` rejects complete results of exactly 50,000 rows**, even with `TOP 50000`, because it does not
  interpret the query. This is documented, and `TOP 49999` works.
- **Large results need several times their size in memory.** The whole answer is held as text while its values are
  parsed, and all values while they are converted. An answer of 107 MB took 500 MB.
  `fetch_batched` limits this to one batch. With all columns of `gaia_source` and the default of 50,000 rows, that is an
  answer of about 60 MB. `Batches::batch_size` makes it smaller.
- **The archive's sums of integers are not exact.** It sends the `SUM` of a `long` column as `double`, so large sums are
  rounded before this crate sees them: the sum of the single value 9007199254740993 arrives as 9007199254740992.
