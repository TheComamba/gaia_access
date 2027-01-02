# PR 3: Port `astro_utils`

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `astro_utils`. Needs PR 2 merged.

Tests the new API on its only known user before it is documented and released. This PR stays a draft until 0.3.0 is
published, and is merged as the last action of PR 4. Fixes to `gaia_access` found here are the first commits of PR 4.

## Steps

### 1. Port `astro_utils` as a trial — open

On a branch in `../../astro_utils`, depend on this crate by path and port both files in `src/stars/gaia/` and the
error conversion.

- Use `fetch_batched` where results can exceed 50,000 rows. The magnitude steps in `fetch_brightest_stars` are
  then no longer required.
- Rows are read with `row.get(gs::RA)`. A branch that still takes them apart as tuples has to be adapted.
- Build the names of simulated stars from the exact `source_id`.

If the new API is awkward anywhere, fix it in `gaia_access` on the branch for PR 4 before continuing. Open the
`astro_utils` PR as a draft and do not merge it: it needs the published version first.

Verify: `astro_utils` passes its tests, and `fetch_brightest_stars(11.)` returns as many stars as a `COUNT(*)`
query reports.
