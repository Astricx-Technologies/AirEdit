#!/usr/bin/env python3
"""Create a disposable, deterministic AirEdit workspace for desktop checks."""
from pathlib import Path
import argparse
import json
import os
import subprocess
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("directory", type=Path, help="Unused path for a new sample repository")
parser.add_argument("--overflow", action="store_true", help="Create enough long paths to exercise both scrollbars")
parser.add_argument("--history", action="store_true", help="Add a real merge and a second page of commits")
args = parser.parse_args()
root = args.directory.resolve()
if root.exists():
    raise SystemExit(f"Choose an unused fixture directory: {root}")
root.mkdir(parents=True)
java = root / "src/main/java"
resources = root / "src/main/resources"
java.mkdir(parents=True)
resources.mkdir(parents=True)
application = java / "Application.java"
application.write_text("""package com.airedit.cargo.controller;

import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RestController;
import org.springframework.http.ResponseEntity;

import com.airedit.cargo.service.CargoService;
import com.airedit.cargo.model.Shipment;
import com.airedit.cargo.error.ShipmentNotFoundException;

@RestController
@RequestMapping("/api/cargo")
public class Application {

    private final CargoService cargoService;

    @GetMapping("/shipment/{id}")
    public Shipment getShipment(@PathVariable Long shipmentId) {
        if (shipmentId < 0) {
            throw new IllegalArgumentException("Hidden café");
        }
        return cargoService.findShipment(shipmentId)
            .orElseThrow(() -> new ShipmentNotFoundException(
                "Shipment not found: " + shipmentId));
    }

    @GetMapping("/shipments")
    public List<Shipment> listShipments() {
        return cargoService.findAllShipments();
    }
}
""", encoding="utf-8")
sql = resources / "query.sql"
sql.write_text("""SELECT
    s.id            AS shipment_id,
    s.tracking_number,
    s.status,
    s.origin,
    s.destination,
    s.weight_kg,
    s.created_at,
    s.updated_at
FROM shipments s
WHERE s.status = 'IN_TRANSIT'
ORDER BY s.updated_at DESC,
         s.id ASC;

-- Count the shipments in transit.
SELECT COUNT(*) AS shipment_count
FROM shipments s
WHERE s.status = 'IN_TRANSIT';

-- Next page
SELECT
    s.id, s.tracking_number, s.status, s.updated_at
FROM shipments s
WHERE s.status = 'IN_TRANSIT'
ORDER BY s.updated_at DESC
LIMIT 50 OFFSET 100;
""", encoding="utf-8")
(root / "index.jsp").write_text("<main>\n  <h1>Cargo shipments</h1>\n</main>\n", encoding="utf-8")
(root / "processor.py").write_text("def process(records):\n    for record in records:\n        print(record)\n", encoding="utf-8")
(root / "main.rs").write_text('fn main() {\n    println!("Cargo loaded");\n}\n', encoding="utf-8")
(root / "tracking.json").write_text(json.dumps({"shipments": [
    {"id": 1001, "cargo": "Electronics", "weightKg": 1250.5, "destination": "Los Angeles", "status": "In Transit"},
    {"id": 1002, "cargo": "Automotive Parts", "weightKg": 2380.0, "destination": "Detroit", "status": "Pending"},
    {"id": 1003, "cargo": "Pharmaceuticals", "weightKg": 875.25, "destination": "New York", "status": "Delivered"},
]}, separators=(",", ":")), encoding="utf-8")
(resources / "application.yml").write_text("cargo:\n  tracking:\n    pageSize: 50\n", encoding="utf-8")
service = java / "CargoService.java"
before = """package com.airedit.cargo.service;

import java.util.List;
import com.airedit.cargo.model.Shipment;

public class CargoService {

    public Shipment findShipment(Long shipmentId) {
        Shipment shipment = repository.findById(shipmentId)
            .orElseThrow(() -> new RuntimeException(
                "Shipment not found: " + shipmentId));
        return shipment;
    }

    public List<Shipment> findAllShipments() {
        return repository.findAll().stream().toList();
    }
}
"""
service.write_text(before, encoding="utf-8")

def git(*args, day=1, author="Alex Chen", data=None):
    env = os.environ.copy()
    env.update(GIT_AUTHOR_DATE=f"2024-04-{day:02}T12:00:00+00:00", GIT_COMMITTER_DATE=f"2024-04-{day:02}T12:00:00+00:00")
    subprocess.run(["git", "-C", str(root), "-c", f"user.name={author}", "-c",
                    "user.email=alex@example.invalid", "-c", "commit.gpgsign=false", *args],
                   input=data, env=env, check=True, stdout=subprocess.DEVNULL)

if args.overflow:
    for index in range(48):
        (root / f"Report_{index:02}_with_a_long_descriptive_name_for_the_navigator.txt").write_text("Row\n",encoding="utf-8")
    (root / "Wide.log").write_text("shipmentId=" + "0123456789"*24 + "\n",encoding="utf-8")

git("init", "--quiet", "--initial-branch=main")
if args.history:
    archive = bytearray()
    for i in range(164):
        subject = f"Record warehouse shipment {i + 1}"
        content = f"Shipment number {i + 1}\n"
        archive.extend((
            f"commit refs/heads/main\ncommitter Alex Chen <alex@example.invalid> {1700000000+i} +0000\n"
            f"data {len(subject)}\n{subject}\nM 100644 inline archive.txt\ndata {len(content)}\n{content}\n"
        ).encode())
    git("fast-import", "--quiet", data=bytes(archive))
    git("restore", "--source=HEAD", "--staged", "--worktree", "--", "archive.txt")
git("add", ".")
git("commit", "--quiet", "-m", "Initial cargo module")
for day, subject, token in [
    (2, "Update cargo service logic", "Cargo service"),
    (3, "Add unit tests for cargo service", "Shipping notes"),
    (4, "Add shipment DTO and mapping", "Shipment DTO"),
    (5, "Improve error handling", "Error handling"),
    (6, "Fix SQL migration", "SQL migration"),
    (7, "Add cargo status endpoint", "Cargo status"),
]:
    (root / "notes.md").write_text(f"# {token}\n\nShipment tracking.\n", encoding="utf-8")
    git("add", "notes.md")
    git("commit", "--quiet", "-m", subject, day=day)

after = before.replace("import java.util.List;", "import java.util.List;\nimport java.util.Optional;")
after = after.replace("Shipment shipment = repository", "return repository").replace("new RuntimeException(", "new ShipmentNotFoundException(").replace("        return shipment;\n", "")
service.write_text(after, encoding="utf-8")
git("add", "src/main/java/CargoService.java")
git("branch", "before-refactor", "HEAD~1")
git("commit", "--quiet", "-m", "Refactor shipment lookup", day=8)
if args.history:
    git("checkout", "-qb", "feature/tracking")
    for day, description, line in [
        (10, "Add tracking preferences", "  trackingEnabled: true\n"),
        (11, "Set shipment retry limit", "  retryLimit: 3\n"),
    ]:
        with (resources / "application.yml").open("a", encoding="utf-8") as f:
            f.write(line)
        git("commit", "-qam", description, day=day, author="Maya Patel")
    git("checkout", "-q", "main")
    (root / "notes.md").write_text("# Tracking\n\nCarrier lookup.\n", encoding="utf-8")
    git("commit", "-qam", "Document carrier lookup", day=9, author="Taylor Reed")
    git("merge", "--quiet", "--no-ff", "feature/tracking", "-m", "Merge tracking preferences", day=12)
    (root / "main.rs").write_text('fn main() {\n    println!("Tracking ready");\n}\n', encoding="utf-8")
    git("commit", "-qam", "Update tracking message", day=13, author="Daniel Kim")
(root / "CargoService.old.java").write_text(before, encoding="utf-8")
service.write_text(after.replace("return repository.findAll().stream().toList();", "return repository.findAll().stream()\n            .filter(shipment -> !shipment.isCancelled())\n            .toList();"), encoding="utf-8")
sql.write_text(sql.read_text(encoding="utf-8").replace("OFFSET 100", "OFFSET 150"), encoding="utf-8")
git("add", "src/main/resources/query.sql")
