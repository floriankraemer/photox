"""Writes shields.io endpoint JSON for the README badges from a CI test run.

Sums the `test result:` lines of the cargo test output in test.log, reads line coverage from lcov.info,
writes badges/tests.json and badges/coverage.json, and prints a Markdown summary.
The paths are fixed, so no input from outside the job reaches the file system.
"""
import json
import os
import re

log, lcov, out = "test.log", "lcov.info", "badges"
os.makedirs(out, exist_ok=True)


def write(name, label, message, color):
    with open(os.path.join(out, name), "w") as f:
        json.dump({"schemaVersion": 1, "label": label, "message": message, "color": color}, f)


def read(path):
    return open(path, errors="replace").read() if os.path.exists(path) else ""


passed = failed = 0
for p, f in re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed", read(log)):
    passed += int(p)
    failed += int(f)
if passed + failed == 0:
    write("tests.json", "tests", "no results", "lightgrey")
elif failed:
    write("tests.json", "tests", f"{passed} passed, {failed} failed", "red")
else:
    write("tests.json", "tests", f"{passed} passed", "brightgreen")

found = hit = 0
for line in read(lcov).splitlines():
    if line.startswith("LF:"):
        found += int(line[3:])
    elif line.startswith("LH:"):
        hit += int(line[3:])
if found:
    pct = hit * 100 / found
    color = "brightgreen" if pct >= 90 else "green" if pct >= 80 else "yellow" if pct >= 60 else "red"
    write("coverage.json", "coverage", f"{pct:.0f}%", color)
else:
    write("coverage.json", "coverage", "unknown", "lightgrey")

print("### Test results\n")
print(f"- Tests: {passed} passed, {failed} failed")
if found:
    print(f"- Line coverage: {pct:.1f}% ({hit} of {found} lines)")
