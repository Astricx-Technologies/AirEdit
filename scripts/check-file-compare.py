#!/usr/bin/env python3
"""Exercise the file comparison menus on a fresh, local sample project."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

PLAN = """package studio.plans;

import java.time.LocalDate;
import java.util.List;
import java.util.Optional;

public class PlanService {
    private final PlanStore store;

    public PlanService(PlanStore store) {
        this.store = store;
    }

    public List<Plan> available(LocalDate day) {
        return store.findAll().stream()
            .filter(plan -> plan.isActive(day))
            .toList();
    }

    public int seats(Plan plan) {
        if (plan.isTeam()) {
            return 8;
        }
        return 1;
    }

    public Optional<Plan> find(String code) {
        return store.find(code);
    }

    public String title(Plan plan) {
        return plan.name();
    }
}
"""


def fixtures(root):
    files = {
        "src/main/java/Application.java": """package studio.plans;

import java.time.LocalDate;

public class Application {
    public static void main(String[] args) {
        var store = new PlanStore();
        var plans = new PlanService(store);
        var today = LocalDate.now();

        for (Plan plan : plans.available(today)) {
            String name = plans.title(plan);
            int seats = plans.seats(plan);
            System.out.printf("%s · %d seats%n", name, seats);
        }
    }
}
""",
        "archive/PlanService.java": PLAN,
        "src/main/java/PlanService.java": PLAN.replace(
            "return 8;", "return 12;").replace(
            "return store.find(code);", "if (code.isBlank()) {\n            return Optional.empty();\n        }\n        return store.find(code.trim());").replace(
            "return plan.name();", 'return plan.name() + " · " + seats(plan);'),
        "src/main/resources/query.sql": "SELECT id, name, seats\nFROM plans\nORDER BY name;\n",
        "index.jsp": "<main>Plans</main>\n",
        "processor.py": "def team_plans(plans):\n    return [p for p in plans if p.team]\n",
        "main.rs": 'fn main() {\n    println!("Plans");\n}\n',
        "tracking.json": '{"plans":[{"name":"Studio","seats":12}]}\n',
    }
    for path, text in files.items():
        target = root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    cases = parser.add_mutually_exclusive_group()
    cases.add_argument("--swap", action="store_true", help="Check swap through Unified and back")
    cases.add_argument("--icons", action="store_true", help="Check icon colors, theme changes, settings and menus")
    cases.add_argument("--json", action="store_true", help="Exercise JSON browsing, transfer, formatting, search and Paste Special")
    cases.add_argument("--search", action="store_true", help="Check Search Everywhere, paged logs and large live tabs")
    cases.add_argument("--focus", action="store_true", help="Check Compare, Find and application menu focus")
    cases.add_argument("--delayed", action="store_true", help="Check redelivery after a partial change scrolls out of view")
    cases.add_argument("--across", action="store_true", help="Check wide rows, independent scrolling and transfers")
    cases.add_argument("--review-gap", action="store_true", help="Check navigation and edits between distant changes")
    cases.add_argument("--review", action="store_true", help="Check Compare targets, scrolling and keyboard transfers")
    cases.add_argument("--navigator", action="store_true", help="Exercise navigation and folding in Files")
    cases.add_argument("--timing-control", action="store_true",
                        help="Run just the pair test, computing syntax afresh after each edit and swap")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires the desktop QA debug executable on macOS")
    with tempfile.TemporaryDirectory(prefix="airedit-plans-") as temp:
        root = Path(temp).resolve() / "PlanStudio"
        originals = fixtures(root)
        env = dict(os.environ, AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
        env.pop("AIREDIT_CAPTURE_THEME", None)
        states = ["file-chooser", "pair-menu", "file-pair", "file-side", "pair-focus",
                  "tab-menu", "pair-picker", "pair-active", "pair-folder", "pair-delay", "pair-blank", "pair-charset",
                  "compare-swap", "compare-resize"]
        env.pop("AIREDIT_QA_COLD_COMPARE_SYNTAX", None)
        if args.review or args.review_gap:
            states = ["compare-gap", "compare-removed", "compare-first"]
        if args.review:
            states += ["compare-key-edge", "compare-keys", "compare-key-readonly",
                      "compare-parts", "compare-prices", "pixel-compare", "compare-shift", "compare-order",
                      "compare-compact", "compare-import", "compare-fields", "compare-wide"]
        if args.across:
            states = ["compare-across-block", "compare-across-part", "compare-across-paired",
                      "compare-wide", "compare-wide-unified", "compare-prices-unified",
                      "matching-json", "matching-csv", "matching-tsv", "matching-long", "matching-pan"]
        if args.across or args.delayed:
            states = (states if args.across else []) + ["compare-across-delay", "compare-across-visible"]
        if args.swap:
            states = ["compare-swap", "compare-resize"]
        if args.search:
            path = "src/main/java/Application.java"
            originals[path] = originals[path].rstrip()[:-1] + """
    public Shipment getShipment(String shipmentId) {
        if (shipmentId.isEmpty()) {
            throw new IllegalArgumentException("Hidden café");
        }
        return shipping.get(shipmentId);
    }
}
"""
            (root / path).write_text(originals[path], encoding="utf-8")
            states = ["everywhere", "search-filters", "search-commands", "search-locations",
                      "search-stream", "search-limits", "search-delay", "search-slow",
                      "search-settings", "small-settings",
                      "private", "clips-settings", "clips-picker", "quick", "language-scroll", "palette"]
        if args.focus:
            states = ["compare-focus-menu", "compare-focus-move", "compare-focus-undo",
                      "compare-focus-ready", "compare-focus-pane", "compare-focus-arrow",
                      "compare-focus-drag", "compare-focus-unified", "compare-focus-pattern", "compare-compact",
                      "find-compare", "find-unified", "find-json", "find-line-end", "compare-motion", "trackpad",
                      "typing-empty", "typing-colors", "typing-priority"]
        if args.icons:
            states = ["icon-cache", "command-icons", "tabs", "tab-menu", "tab-motion",
                      "settings", "editor-settings", "theme-list", "appearance-input", "small-fonts",
                      "palette", "palette-shortcuts", "language", "language-scroll",
                      "quick", "pair-menu", "compare-focus-arrow", "workspace", "sql-editor"]
        if args.json:
            states = [
                "json-diff-branch-left", "json-diff-branch-right", "json-diff-branch-menu", "json-diff-branch-stale",
                "json-diff-value-left", "json-diff-value-right", "json-diff-value-menu",
                "json-diff-value-stale", "json-diff-value-away", "json-diff-locate", "json-diff-browse",
                "json-diff-added", "json-diff-removed", "json-diff-whole", "json-diff-stale",
                "json-diff-rapid", "json-diff-cancel", "json-diff-pages", "json-diff-search", "json-changes",
                "json-reveal", "json-diff-volume", "compare-precise-edge", "compare-unified-scroll",
                "compare-unified-switch", "compare-prices", "compare-motion", "compare-focus-unified",
                "compare-swap", "compare-resize", "compare-prices-unified", "compare-wide-unified",
                "find-unified", "compare-gap", "compare-removed", "compare-first", "compare-key-edge",
                "compare-keys", "compare-key-readonly", "compare-focus-arrow", "trackpad", "matching-csv",
                "matching-json", "compare-parts", "compare-across-delay", "compare-across-visible",
                "compare-across-part", "compare-across-block", "compare-across-paired", "compare-compact",
                "compare-fields", "compare-order", "compare-shift", "matching-pan", "json-workflow", "json-colors", "json-position",
                "paste-tree", "json-tree", "paste-special", "find-json", "json", "small-json", "dropdown",
                "layout-picker", "fonts", "small-fonts",
            ]
        if args.navigator:
            states = ["files-keys", "files-pan", "files-fold", "files-type", "files-bench"]
        if args.timing_control:
            states = ["file-pair"]
            env["AIREDIT_QA_COLD_COMPARE_SYNTAX"] = "1"
        subprocess.run([sys.executable, Path(__file__).with_name("visual-capture.py"),
                        args.binary, root, args.output, *states], env=env, check=True)
        for name, text in originals.items():
            if (root / name).read_text(encoding="utf-8") != text:
                raise SystemExit(f"Unexpected write to {name}")


if __name__ == "__main__":
    main()
