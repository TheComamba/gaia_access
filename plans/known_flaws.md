# Known flaws

Flaws found while working on the plans and not fixed there. Remove an entry when it is fixed.

- **CI accepts clippy warnings.** [tests.yml](../.github/workflows/tests.yml) runs clippy without `-D warnings`, and
  clippy exits with 0 on warnings. New warnings only show up in the log.
- **CI does not lint the tests.** The same step lacks `--all-targets`, so clippy skips `tests/` and all `#[cfg(test)]`
  modules.
- **The crate's README is wrong about `cargo test`.** [README.md](../README.md), under development, says that it fails
  without features. It passes, but skips `tests/generated_tables.rs` and everything else that needs a table, so a
  contributor can believe that everything was tested.
- **The weekly update check names a wrong path.** When it fails,
  [check_for_updates.yml](../.github/workflows/check_for_updates.yml) asks to run `./generate_code.sh`. The script is
  `./scripts/generate_code.sh`.
- **Tests fail behind a proxy.** ureq also sends requests to `127.0.0.1` through the proxy in `HTTP_PROXY` or
  `ALL_PROXY`, so 34 offline tests fail if one is set. They pass with `NO_PROXY=127.0.0.1`.
- **The row limit is hard-coded.** `Client` recognises truncated results by the archive's limit of 50,000 rows. If the
  archive lowers it, or `Client::endpoint` names a server with a lower one, truncated results look complete again.
  `fetch_batched` then takes a batch with fewer rows than requested for the last one and silently loses the rest.
- **`fetch_adql` rejects complete results of exactly 50,000 rows**, even with `TOP 50000`, because it does not
  interpret the query. This is documented, and `TOP 49999` works.
- **Large results need several times their size in memory.** The whole answer is held as text while its values are
  parsed, and all values while they are converted. An answer of 107 MB took 500 MB.
  `fetch_batched` limits this to one batch, but a batch always has 50,000 rows. With all columns of `gaia_source`, that
  is an answer of about 60 MB. There is no way to ask for smaller batches, which would also help against timeouts.
- **Timeouts and answers that are too large cannot be told apart in code.** Both are an `Error::Http`, and only the
  message says which one it is, so a caller cannot decide whether repeating the request makes sense. This matters
  most for `fetch_batched`, which repeats the same batch after every error.
- **The archive's sums of integers are not exact.** It sends the `SUM` of a `long` column as `double`, so large sums are
  rounded before this crate sees them: the sum of the single value 9007199254740993 arrives as 9007199254740992.
