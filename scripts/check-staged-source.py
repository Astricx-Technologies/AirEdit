#!/usr/bin/env python3
"""Compare tested AirEdit build inputs with a candidate checkout's Git index.

Run from the tested tree. The candidate's working files may differ from what
will be committed. Never stage, update the index or write Git objects here.
"""
import argparse
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import sys

FILES = ("Cargo.toml", "Cargo.lock", "build.rs", "LICENSE")
TREES = ("src", "crates", "assets", "packaging")


def git(root, *args):
    return subprocess.check_output(["git", "--no-optional-locks", "-c", "core.fsmonitor=false",
                                    "-C", root, *args])


def source(root, algorithm):
    def inputs():
        for name in FILES:
            yield root / name
        for name in TREES:
            folder = root / name
            if folder.is_symlink() or not folder.is_dir():
                raise ValueError(f"Missing or linked source directory {folder}")
            for path in folder.rglob("*"):
                if path.is_symlink():
                    raise ValueError(f"Linked input {path}")
                if not path.is_dir() and path.name != ".DS_Store":
                    yield path

    files = {}
    for path in inputs():
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode):
            raise ValueError(f"Expected a regular file at {path}")
        mode = "100755" if info.st_mode & stat.S_IXUSR else "100644"
        # Raw Git blob ID. A checkout filter or line ending conversion that
        # would change tested bytes needs review before release.
        data = path.read_bytes()
        blob = hashlib.new(algorithm, f"blob {len(data)}\0".encode(), usedforsecurity=False)
        blob.update(data)
        files[path.relative_to(root).as_posix()] = mode, blob.hexdigest()
    return files


def compare(root, candidate):
    if git(candidate, "rev-parse", "--show-prefix").strip():
        raise ValueError("Provide the root of the candidate checkout")
    expected = source(root, git(candidate, "rev-parse", "--show-object-format").decode().strip())
    staged = {}
    for record in git(candidate, "ls-files", "--stage", "-z", "--", *FILES, *TREES).split(b"\0"):
        if not record:
            continue
        meta, name = record.split(b"\t", 1)
        mode, blob, stage = meta.decode().split()
        if stage != "0":
            raise ValueError(f"Unmerged entry {name!r}")
        staged[os.fsdecode(name)] = mode, blob

    missing = expected.keys() - staged.keys()
    extra = staged.keys() - expected.keys()
    changed = {p for p in expected.keys() & staged.keys() if expected[p] != staged[p]}
    print(f"Tested inputs {len(expected)}, staged inputs {len(staged)}, "
          f"missing {len(missing)}, different {len(changed)}, extra {len(extra)}")
    for status, names in (("MISSING", missing), ("DIFFERENT", changed), ("EXTRA", extra)):
        for name in sorted(names):
            print(status, repr(name))
    return int(bool(missing or changed or extra))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="Root of the Git checkout to inspect")
    args = parser.parse_args()
    try:
        sys.exit(compare(Path(__file__).resolve().parents[1], args.candidate.resolve()))
    except (subprocess.CalledProcessError, ValueError, OSError) as error:
        sys.exit(f"Cannot verify staged source. {error}")
