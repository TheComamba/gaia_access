# PR 2: Sending queries

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Needs PR 1 merged.

Adds everything that talks to the archive: single requests, free ADQL and downloads in batches. CI comes first, so that
a busy archive cannot fail this PR.

## Steps

### 1. Update CI — open

In [tests.yml](../.github/workflows/tests.yml):

- Run only the offline tests on the three operating systems, and the live tests in a separate job that is allowed
  to fail. Keep `scripts/test.sh` running everything.
- Pass `--all-features` to the clippy step, which otherwise skips the generated modules.

Verify: `cargo clippy --all-features --all-targets` reports no warnings, and the offline tests pass without a
network connection.

The live tests are added in the following steps, so the separate job has nothing to run at first.

### 2. Send queries — open

- `Client` with endpoint, timeout and response size limit. ureq has a 10 MB default for the size and no default
  timeout, so set both explicitly and document the values.
- `client.fetch(&query)` and the shortcut `query.fetch()`, sent as POST.
- `Error::Service` with the message taken from the archive's VOTable or HTML answer. ureq turns such answers into
  errors and drops the body by default (`http_status_as_error`).
- `Error::Truncated` when 50,000 rows arrive, unless `.top(n)` with `n` up to 50,000 was set.
- `client.fetch_adql("…")`, returning column names and rows of a new `#[non_exhaustive]` value enum.

Verify offline, with a small local HTTP server in the tests: success, HTTP 400, HTTP 503, truncation, and a
response over 10 MB. Add three ignored live tests: a DR4 `gaia_source` query with text, integer, float and boolean
columns, a query with an array column, and an invalid query whose error contains the archive's explanation.

### 3. Fetch in batches — open

Implement `fetch_batched` on `Client` and `Query` as described in the proposal, under "More than 50,000 rows".
Keep the batch size configurable inside the crate, so tests can use small batches.

Verify offline against the local server: several batches, a result that ends exactly at a batch boundary, repeated
keys across a boundary, one key filling a whole batch, null keys, `.top(n)` across batches, a key that was not
selected, and a retry after an HTTP 503 without lost or repeated rows. Add one ignored live test with small
batches.
