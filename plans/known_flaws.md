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
