# Contributing to AirEdit

Small, reproducible examples are especially useful. Use invented content and remove personal paths from screenshots. Follow [the security policy](SECURITY.md) for sensitive reports.

## Suggest a change

Search [existing issues](https://github.com/Astricx-Technologies/AirEdit/issues) first. If the idea is new, open a feature request with the editing task, a sample input and the result you want. For bugs, include the operating system, architecture, build, steps and actual result.

## Send a pull request

1. Fork AirEdit. Create a topic branch from the latest upstream `main`.
2. Follow the [build instructions](README.md#build-from-source). Keep the change focused and add a regression test where possible.
3. Run the checks below. For UI work, include light and dark screenshots and describe keyboard and focus behavior. For large-file work, report file size, timings and peak memory on the same machine before and after.
4. Push to your fork and open a pull request against `Astricx-Technologies/AirEdit:main`. Link the issue, explain how you tested the change and identify platforms you could not test.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 scripts/check-cli.py
```

An Astricx maintainer reviews changes. Updates require fresh approval. Resolve review conversations before merging. Only maintainers publish releases.

## Desktop checks

The launch check uses disposable profiles and needs a desktop. On Linux without a display use xvfb-run -a before the test and launch commands. On Windows use python instead of python3.

On Windows and Linux also run the launcher check. Windows exercises the installer’s Open With command line using the debug binary. Linux opens the desktop entry twice through GIO on a separate virtual display. The test requires xvfb, xauth, libglib2.0-bin and xdotool on Ubuntu. It leaves file associations unchanged.

```sh
python3 scripts/check-launcher.py
```

The optional screenshot scripts require Python 3 with Pillow, Git and a running desktop. Use a fresh folder for the synthetic project. The examples below use a debug build on macOS or Linux.

```sh
cargo build --locked
python3 scripts/visual-fixtures.py dist/example
python3 scripts/visual-capture.py target/debug/airedit dist/example dist/screens workspace compare private everywhere
```

Keep generated captures and installers out of source commits unless you intentionally update the documentation.
