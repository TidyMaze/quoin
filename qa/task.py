#!/usr/bin/env python3
"""Update one row of TASKS.csv safely: qa/task.py <id> <status> [note]
   or add a row: qa/task.py add <agent> <order> <task> [depends_on] [note]
Re-reads the file, writes atomically, then runs `csvedit validate`."""
import csv, os, subprocess, sys, glob
P = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "TASKS.csv")
rows = list(csv.reader(open(P, newline="")))
a = sys.argv[1:]
if a and a[0] == "add":
    ids = [int(r[0][1:]) for r in rows[1:] if r[0][1:].isdigit()]
    new = f"T{max(ids)+1:02d}"
    rows.append([new, a[1], a[2], a[3], "todo", a[4] if len(a) > 4 else "", a[5] if len(a) > 5 else ""])
    print("added", new)
else:
    if a[1] not in ("todo", "doing", "done", "blocked"): sys.exit("status: todo|doing|done|blocked")
    hit = [r for r in rows if r[0] == a[0]]
    if not hit: sys.exit("no row " + a[0])
    hit[0][4] = a[1]
    if len(a) > 2: hit[0][6] = a[2]
tmp = P + ".tmp"
with open(tmp, "w", newline="") as f: csv.writer(f, lineterminator="\r\n").writerows(rows)
os.replace(tmp, P)
cli = sorted(glob.glob(os.path.join(os.path.dirname(P), "target-*/release/csvedit")))
if cli: subprocess.run([cli[0], "validate", P], check=True)
