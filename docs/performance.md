# Measuring AirEdit

[Task guides](README.md) · [File limits](large-files.md)

## What we measured

These are historical observations from one pre-1.0.4 development build with desktop QA enabled. Apple M5, 24 GiB memory, macOS 27.3.1, inactive 1180 × 740 client at 2×. Cache state was uncontrolled. Results vary with file layout, build, storage, OS and window state.

| Task | Measurement | Scope |
| --- | --- | --- |
| Blank document ready | 98.62 ms median of seven warm starts | Process launch to editable buffer. First observed launch 99.90 ms. |
| First blank frame | 102.10 ms warm median | Process launch to toolkit flush. |
| First page of a 1 GB log | 162.35 ms to flush, 168.14 ms to client bitmap | Single observation from main entry. Sparse fixture, approximately 4 MB written at each end. No full scan. |
| Typing | 4.827 ms highest p95 | 20 scenarios of 40 edits, ending at toolkit flush. |
| Idle | 0.218% CPU, 67.60 MB physical footprint | Medians of three runs, CPU from seconds 1–5 and footprint at 5 seconds. MB is decimal. |

Warm samples in run order, in milliseconds

| Run | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Editable | 99.91 | 102.44 | 87.37 | 89.48 | 86.72 | 98.62 | 102.67 |
| Flush | 103.44 | 105.95 | 90.86 | 92.95 | 90.16 | 102.10 | 106.20 |

A toolkit flush precedes physical screen presentation. A first page says little about scanning a dense file or writing an edit. The exact development revision was not recorded with these samples. Use the following protocol for new measurements and record the commit, build flags, hardware, filesystem, free space and cache conditions alongside the raw samples.

## Repeat a dense log test

Start with a built executable. The [harness](../scripts/check-large-logs.py) uses AirEdit’s existing `--benchmark-editor` mode. Check the recipe without running AirEdit or writing a large log first.

```sh
python3 scripts/check-large-logs.py --self-test
```

On a test volume with enough space, select the sizes explicitly. These commands are examples for a machine provisioned for the workload.

```sh
python3 scripts/check-large-logs.py /path/to/airedit --gb 1 5 10 --runs 5 --directory /path/to/test-volume
```

Each size uses one disposable file of 128-byte ASCII rows ending in LF. The script writes all bytes and requires an extra 2 GB free. Compression, deduplication and the write cache can affect results. It starts a process per sample, checks three `tail-marker` hits (first, middle, last row), reports each sample and the medians as JSON, then cleans up that size. The opening timer covers core document loading. The search timer includes scanning to EOF. Neither includes rendering or process startup. No dense 1, 5 or 10 GB timings have been verified here.

## Repeat desktop measurements

On macOS with a desktop QA executable and the script dependencies, run [check-inactive-startup.py](../scripts/check-inactive-startup.py) with the executable, a fresh output directory and `--warm 7`. Repeat with a separate directory and `--log` for the sparse first-page case. Keep both JSON outputs. Use [check-typing.py](../scripts/check-typing.py) and [check-footprint.py](../scripts/check-footprint.py) for input and idle costs. Measure Follow Log, edits, replacement writes and comparisons separately. A fair comparison needs identical inputs, OS, hardware, versions, settings and timing boundaries.
