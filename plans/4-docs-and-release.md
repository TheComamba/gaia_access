# PR 4: Documentation and release 0.3.0

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Needs the port in PR 3 finished, but not merged.

Contains any API fixes found in PR 3, then the documentation and the release preparation. The last step happens after
this PR is merged.

## Steps

### 1. Update the documentation — open

- [README.md](../README.md) and `src/lib.rs`: new examples based on `gaiadr4`, one feature per schema, version `0.3.0`, and
  sections on null values, the 50,000-row limit, `fetch_adql` and `Client::retry`. Show the last one early, because
  a plain `fetch()` fails whenever the archive is overloaded. The column `teff_gspphot` is called `teff` in
  DR4's `gaia_source`. Correct "hundreds of thousands of stars" in `src/lib.rs` to "over one billion stars".
- Mark examples that need the network as `no_run`.
- `Cargo.toml`: add the section below, outside the generated part. docs.rs builds only default features unless
  told otherwise, and this crate has none.

  ```toml
  [package.metadata.docs.rs]
  all-features = true
  ```

Verify: `cargo test --all-features --doc` passes offline, and `cargo doc --all-features --no-deps` shows the
`gaiadr4` module.

### 2. Prepare the release — open

- Run `./scripts/generate_code.sh` again, in case the archive has changed its tables. Commit any changes.
- Set the version in `Cargo.toml` to `0.3.0`, without `-pre`.
- Add a `# [0.3.0]` entry to [CHANGELOG.md](../CHANGELOG.md), in the style of the existing entries:
  - `BREAKING`: the redesigned API, with a before-and-after example, and the features per schema. For example,
    `gaiadr3_gaia_source` becomes `gaiadr3`. Thresholds for `float` columns are now `f32`, so a star stored as 6.7 is no
    longer `< 6.7`.
  - `Added`: Gaia DR4, typed values, more conditions, `fetch_batched`, `count`, `fetch_adql`, and
    `Client` with `retry`.
  - `Fixed`: silently truncated results, precision of large integers, queries on boolean and array columns, null
    metadata, responses over 10 MB, and lost error messages.

Verify: `./scripts/test.sh` passes completely, including the live tests, and `./scripts/check_licenses.sh`
passes.

### 3. Publish — open

Publishing cannot be undone, so get the user's go-ahead before running `--execute`.

- Merge this PR into `main` and release from there.
- Run `./scripts/publish.sh` as a dry run and check that it announces version 0.3.0.
- Run `./scripts/publish.sh --execute`.
- Create the GitHub release for the tag `v0.3.0` by hand.
- Switch the `astro_utils` PR (PR 3) from the path to version `0.3.0`, then merge it.

Verify: crates.io lists 0.3.0, and docs.rs shows the `gaiadr4` module.
