# PR 1: New core types and generated tables, including DR4

Read [README.md](README.md) and [api-redesign.md](api-redesign.md) first.

Repository: `gaia_access`. Branch: `preparing-dr-4`.

Replaces the old API with typed columns and regenerates all tables to match. The core types and the generator belong
in one PR, because the crate has no tables in between. Sending queries follows in PR 2, so do not publish from `main`
until PR 4.

Use one commit for the core types and one for the generator with its output. Reviewers can skip `src/data/`.

## Steps

### 1. Check how the archive writes NaN — closed

### 2. Write the core types — closed

### 3. Rewrite the generator — closed
