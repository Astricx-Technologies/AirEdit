#!/usr/bin/env python3
"""Exercise a local AirEdit debug executable in a graphical session, with disposable state."""
import argparse
import json
import os
import platform
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time

default = 'target/debug/airedit.exe' if sys.platform == 'win32' else 'target/debug/airedit'
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('binary', nargs='?', type=Path, default=Path(default))
parser.add_argument('--blank-only', action='store_true',
                    help='Measure three normal blank launches with separate disposable profiles')
parser.add_argument('--report', type=Path, help='Save timing samples as JSON in a new file')
args = parser.parse_args()
binary = args.binary.resolve()
if args.report and args.report.exists():
    parser.error('Choose a new file for the report.')

if sys.platform == 'win32':
    # Only used by this benchmark. The editor has no Python dependency.
    import psutil


def physical_footprint(pid):
    # Only inspect the temporary child we launched. macOS physical footprint
    # and resident mappings from ps are different accounting measures.
    if sys.platform != 'darwin':
        return None
    result = subprocess.run(['vmmap', '-summary', str(pid)], timeout=10,
                            capture_output=True, text=True)
    line = re.search(r'^Physical footprint:\s*(.*)$', result.stdout, re.M)
    peak = re.search(r'^Physical footprint \(peak\):\s*(.*)$', result.stdout, re.M)
    surface = re.search(r'^IOSurface\s+\S+\s+(\S+)\s+(\S+)', result.stdout, re.M)
    return {
        'macOS IOSurface resident': surface.group(1) if surface else 'unavailable',
        'macOS IOSurface dirty': surface.group(2) if surface else 'unavailable',
        'macOS physical footprint': line.group(1) if line else 'unavailable',
        'macOS peak footprint': peak.group(1) if peak else 'unavailable',
    }


def sample(pid):
    if sys.platform == 'win32':
        process = psutil.Process(pid)
        cpu = process.cpu_times()
        return process.memory_info().rss / (1024 * 1024), cpu.user + cpu.system
    if sys.platform == 'linux':
        # ps TIME can round the entire six-second CPU sample to zero.
        # The command name in stat can itself contain spaces and parentheses.
        proc = Path('/proc') / str(pid)
        fields = (proc / 'stat').read_bytes().rsplit(b') ', 1)[1].split()
        seconds = (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')
        pages = int((proc / 'statm').read_bytes().split()[1])
        return pages * os.sysconf('SC_PAGE_SIZE') / (1024 * 1024), seconds
    value = subprocess.check_output(['ps', '-o', 'rss=,time=', '-p', str(pid)], text=True)
    rss, duration = value.split()
    seconds = 0
    for number in duration.split(':'):
        seconds = seconds * 60 + float(number)
    return int(rss) / 1024, seconds


def launch(folder, env, *paths, idle=False):
    log = folder / 'launch.log'
    with log.open('wb') as output:
        start = time.monotonic()
        origin = time.clock_gettime_ns(time.CLOCK_UPTIME_RAW) if sys.platform == 'darwin' else None
        child = subprocess.Popen([binary,'--profile-startup',*paths],env=env,stderr=output)
        observations = {}
        try:
            while time.monotonic()-start < 10:
                lines = log.read_text(errors='replace')
                stamps = {k:float(v) for k,v in re.findall(r'airedit (.*?): ([\d.]+) ms',lines)}
                elapsed = round((time.monotonic()-start)*1000, 2)
                for phase in ('editor ready', 'first frame', 'paged flush'):
                    if phase in stamps:
                        observations.setdefault(f'launch to {phase}', elapsed)
                # Don't terminate the client midway through submitting its
                # first window. Slow opens skip the explicit submission.
                if ('first frame' in stamps and 'editor ready' in stamps
                        and ('submitting window' not in stamps or 'initial transaction' in stamps)
                        and (not paths or 'paged flush' in stamps)):
                    stamps.update(observations)
                    # Keep the historical parent timings above. On macOS, also
                    # remove polling jitter with the clock shared by both processes.
                    entry = re.search(r"^AirEdit main entry uptime: (\d+) ns$", lines, re.M)
                    if origin is not None and entry:
                        pre_main = (int(entry[1]) - origin) / 1_000_000
                        if pre_main < 0 or stamps['first frame'] < stamps['editor ready']:
                            raise RuntimeError(f"Invalid first-window timings\n{lines}")
                        stamps['launch to main'] = round(pre_main, 2)
                        for stage in ('editor ready', 'first frame'):
                            measured = round(pre_main + stamps[stage], 2)
                            if measured > stamps[f'launch to {stage}'] + .1:
                                raise RuntimeError(f"Inconsistent process clocks\n{lines}")
                            stamps[f'shared clock to {stage}'] = measured
                    if idle:
                        time.sleep(2)
                        _, cpu = sample(child.pid)
                        then = time.monotonic()
                        time.sleep(6)
                        rss, end = sample(child.pid)
                        interval = time.monotonic() - then
                        if sys.platform == 'darwin':
                            stamps.update(physical_footprint(child.pid))
                        metric = 'working set MiB' if sys.platform == 'win32' else 'RSS MiB'
                        stamps[metric] = round(rss,2)
                        stamps['idle interval s'] = round(interval, 3)
                        stamps['idle CPU %'] = round((end-cpu)*100/interval,3)
                    return stamps
                if child.poll() is not None:
                    break
                time.sleep(.002)
            raise RuntimeError(log.read_text(errors='replace'))
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)
            if b"panicked at" in log.read_bytes():
                raise RuntimeError(log.read_text(errors="replace"))


def interaction(binary, mode, folder, env):
    run = subprocess.run([binary, '--visual-qa', mode, 'white', folder, folder / 'unused.ppm'],
                         env=env, stderr=subprocess.PIPE, text=True, timeout=30)
    print(run.stderr, file=sys.stderr, end='', flush=True)
    run.check_returncode()
    if "panicked at" in run.stderr:
        raise RuntimeError(f"Callback panic in {mode}")
    if mode == 'wheel':
        if "PASS queued scroll stays in original tab" not in run.stderr:
            raise RuntimeError("Wheel checks did not complete")
        if "PASS precise horizontal movement and reversal" not in run.stderr:
            raise RuntimeError("Horizontal scrolling did not pass")
        return {"queued_scroll_isolated": True, "fractional_horizontal": True}
    if mode == "compare-motion":
        sample = re.search(r"Compare scroll through flush: median ([\d.]+) ms, p95 ([\d.]+) ms", run.stderr)
        if (sample is None or "PASS asymmetric Compare scrolling" not in run.stderr
                or run.stderr.count("PASS linked Compare scrolling matches full repaint") != 3):
            raise RuntimeError("Incomplete linked scrolling checks")
        return {"median_ms": float(sample[1]), "p95_ms": float(sample[2]),
                "stable_frames": 30, "repaint_checks": 3}
    measurements = {
        "styled" if name.startswith("Styled") else name:
            {"median_ms": float(median), "p95_ms": float(p95)}
        for name, median, p95 in re.findall(
            r'^(typing|scrolling|Styled \d+ bytes): median ([\d.]+) ms, p95 ([\d.]+) ms',
            run.stderr, re.M)
    }
    expected = {"styled"} if mode == 'styled' else {"typing", "scrolling"}
    if set(measurements) != expected:
        raise RuntimeError(f"Incomplete {mode} timing data")
    return measurements


def medians(samples):
    # Optional events (e.g. an early submission) can vary by launch.
    return {k: statistics.median(run[k] for run in samples)
            for k in samples[0] if all(k in run for run in samples)}


with tempfile.TemporaryDirectory(prefix='airedit-regression-') as tmp:
    print(platform.platform(), platform.machine(), binary, flush=True)
    hardware = dict(os=platform.platform(), arch=platform.machine(), cpu=platform.processor())
    if sys.platform == 'darwin':
        for name, key in (('machdep.cpu.brand_string', 'cpu'), ('hw.memsize', 'ram_bytes')):
            value = subprocess.check_output(['sysctl', '-n', name], text=True).strip()
            hardware[key] = int(value) if key == 'ram_bytes' else value
            print(f"{name}: {value}", flush=True)
    elif sys.platform == 'win32':
        hardware["ram_bytes"] = psutil.virtual_memory().total
    elif sys.platform == 'linux':
        hardware["ram_bytes"] = os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES")
    if sys.platform != 'darwin':
        print(hardware, flush=True)
    folder = Path(tmp)
    if args.blank_only:
        # A hidden QA client has different window server allocations. Use
        # the ordinary launch path and retain every observed sample.
        samples = []
        for n in range(3):
            case = folder / f'profile-{n}'
            case.mkdir()
            env = dict(os.environ, AIREDIT_STATE_DIR=str(case / 'state'))
            stamps = launch(case, env, idle=True)
            print('Blank client', n + 1, stamps, flush=True)
            samples.append(stamps)
        if args.report:
            report = {
                'hardware': hardware,
                'executable': binary.name,
                'mode': 'Normal blank windows, separate profiles, no image capture',
                'timing': ('Times in ms. Parent polls every 2 ms. CPU sampled over six seconds '
                           'beginning two seconds after first draw. Memory sampled at the end. '
                           'Physical footprint and IOSurface values use macOS vmmap units.'),
                'first_cache_uncontrolled': samples[0],
                'repeat': samples[1:],
            }
            with args.report.open('x', encoding='utf-8') as out:
                json.dump(report, out, indent=2)
                out.write('\n')
        sys.exit(0)
    env = dict(os.environ, AIREDIT_STATE_DIR=str(folder / 'state'))
    initial = launch(folder, env, idle=True)
    print('First observed run, caches uncontrolled', initial, flush=True)
    runs = [launch(folder,env) for _ in range(5)]
    print('Five warm runs, median', medians(runs), flush=True)
    # Exercise launch with real editor-managed text. Keep the profile and all
    # its settings separate from both the blank runs and the user's session.
    recovery = folder / "restore"
    recovery.mkdir()
    draft = {
        "name": "Recovered.log", "text": ("event queued for delivery".ljust(79) + "\n") * 50000,
        "format": {"encoding": "Utf8", "line_ending": "Lf", "mixed": False}, "cursor": 0,
    }
    state = recovery / "session.json"
    original = json.dumps({"tabs": [draft]}).encode("utf-8")
    state.write_bytes(original)
    restored = [launch(folder, dict(env, AIREDIT_STATE_DIR=str(recovery))) for _ in range(3)]
    assert state.read_bytes() == original, "Launch replaced the recovery fixture"
    print('Three launches with 4 MB unsaved text, median',
          medians(restored), flush=True)
    log = folder/'fixture.log'
    line = b'2026-01-01 10:00:00 INFO Request completed'.ljust(79)+b'\n'
    chunk = line * 12500
    with log.open('wb') as f:
        for _ in range(1000):
            f.write(chunk)
    assert log.stat().st_size == 1_000_000_000
    paged = launch(folder, env, log)
    print('Freshly written 1 GB fixture', paged, flush=True)
    modes = ['wheel', 'interaction', 'styled', 'compare-motion']
    if os.environ.get('AIREDIT_COMPARE_LIGATURES') == '1':
        modes.extend(['interaction-ligatures', 'interaction-plain'])
    results = {mode: interaction(binary, mode, folder, env) for mode in modes}
    if args.report:
        report = {
            "hardware": hardware,
            "executable": binary.name,
            "timing": "Milliseconds. Parent observations poll at 2 ms intervals. No screen presentation timing.",
            "first_cache_uncontrolled": initial,
            "warm": runs, "warm_median": medians(runs),
            "restore_4mb": restored, "restore_4mb_median": medians(restored),
            "fresh_log_1gb": paged, "synthetic_flush": results,
        }
        with args.report.open("x", encoding="utf-8") as out:
            json.dump(report, out, indent=2)
            out.write("\n")
