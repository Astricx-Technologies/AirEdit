"""Check the Windows or Linux renderer with no user profile or output destination."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def invoke(payload, success):
    result = subprocess.run([binary, "--airedit-pdf-pipe"], input=payload, capture_output=True,
                            env=env, cwd=home, timeout=30)
    if success:
        if result.returncode or len(result.stdout) < 2:
            raise RuntimeError("PDF renderer unavailable or unexpectedly closed")
        return int.from_bytes(result.stdout[:2], "big"), result.stdout[2:]
    if result.returncode == 0 or result.stdout:
        raise RuntimeError("The worker accepted malformed input")


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.platform not in {"win32", "linux"}:
        raise SystemExit("Run on Windows or Linux with a path to the AirEdit debug executable")
    binary = Path(sys.argv[1]).resolve()
    header = b"AEP1\x04\0\0\0\x0eJetBrains Mono"
    with tempfile.TemporaryDirectory(prefix="airedit-pdf-") as home:
        state = Path(home, "state")
        env = dict(os.environ, AIREDIT_STATE_DIR=str(state), TMPDIR=home, TMP=home, TEMP=home)
        for invalid in [b"", b"AEP1", header, header + b"a\0b", header + b"\xff",
                        header + b"x" * ((2 << 20) + 1)]:
            invoke(invalid, False)
        pages, output = invoke(header + b"line\n" * 30001, True)
        if pages or b"500 pages" not in output or b"%PDF-" in output:
            raise RuntimeError("Expected a limit message and no partial PDF")
        pages, output = invoke(header + b"row\t1\n" * 61, True)
        if pages != 2 or not output.startswith(b"%PDF-") or not output.rstrip().endswith(b"%%EOF"):
            raise RuntimeError("Incomplete two-page PDF")
        if state.exists() or list(Path(home).rglob("*.pdf")):
            raise RuntimeError("The worker opened a profile or left temporary PDF files")
        print("PASS six invalid snapshots, 501-page refusal, two-page retry and clean temporary state")
