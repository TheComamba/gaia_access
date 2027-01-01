# PR 2: Sending queries

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Needs PR 1 merged.

Adds everything that talks to the archive: single requests, free ADQL and downloads in batches.

## Steps

### 1. Update CI — closed

### 2. Send queries — closed

### 3. Fetch in batches — open

Implement `fetch_batched` on `Client` and `Query` as described in the proposal, under "More than 50,000 rows".
Keep the batch size configurable inside the crate, so tests can use small batches. Let the message of
`Error::Truncated` and the documentation of `Client::fetch` and `Query::fetch` point to `fetch_batched`.

Verify offline against the local server: several batches, a result that ends exactly at a batch boundary, repeated
keys across a boundary, one key filling a whole batch, null keys, `.top(n)` across batches, a key that was not
selected, and a retry after an HTTP 503 without lost or repeated rows. Add one ignored live test with small
batches.
