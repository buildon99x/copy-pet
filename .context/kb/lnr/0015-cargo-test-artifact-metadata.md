# LNR-0015: Resolve the current test executable through Cargo metadata

Date: 2026-12-11

The macOS smoke helper guessed `target/release/deps/*.d` paths to locate a
prebuilt library-test binary. The Rust 1.100.1 hosted runner emitted artifacts
under `target/release/build/clipcat/<hash>/out` instead. Builds, tests and
packaging succeeded, while the smoke helper could not find its test executable.

Run `cargo test --offline --locked --release --lib --no-run --message-format=json`
before starting the GUI fixture. Select one existing `compiler-artifact` whose
target is the ClipCat library, `profile.test` is true and `executable` is present.
Do not glob a guessed layout or execute unknown candidates with `--list`: a main
binary can start an application instead of listing tests.

Libtest can exit successfully when an exact filter matches zero tests. Remove
the one known synthetic result file before running the selected test, require
new evidence afterward, and retain expected-PID/content assertions. A leftover
JSON file must never convert an unexecuted probe into success. Mocked tests cover
layout independence, main/non-test rejection, missing artifacts, GUI launch
ordering and stale evidence. Canonicalize expected paths for Darwin's `/var` to
`/private/var` temporary-directory symlink.
