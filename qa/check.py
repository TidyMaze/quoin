"""Run corpus through the CLI. Usage: python3 -I qa/check.py BIN corpus_dir [case-substring...]
CLI contract assumed (adjust here if the real CLI differs):
  BIN validate FILE [args...]   exit 0 = ok; nonzero = error, stdout+stderr contains 'LINE:COL' (1-based)
  BIN info FILE [args...] --json  prints JSON with 'rows' and 'fields' (skipped as n/a if unparsable)
  BIN convert FILE -o OUT [args...]  same dialect in/out; output must be byte-identical to FILE
Exit code 1 if any non-ambiguous FAIL."""
import json, os, re, subprocess, sys, tempfile, glob
BIN = sys.argv[1]
D = sys.argv[2]
PAT = sys.argv[3:]  # substrings of case names; empty = all
def run(cmd):
    try:
        r = subprocess.run(cmd, capture_output=True, timeout=120)
        return r.returncode, (r.stdout + r.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return 124, "timeout"
if not os.access(BIN, os.X_OK): print("binary missing:", BIN); sys.exit(2)
rows, nfail, tmp = [], 0, tempfile.mkdtemp(prefix="qa-rt-")
for ep in sorted(glob.glob(os.path.join(D, "*.expect.json"))):
    f = ep[:-len(".expect.json")]
    name = os.path.basename(f)
    if PAT and not any(p in name for p in PAT): continue
    e = json.load(open(ep))
    a = e.get("args", [])
    amb = e.get("ambiguous", False)
    rc, out = run([BIN, "validate", f] + a)
    notes, ok = [], True
    if e["verdict"] == "ok":
        if rc != 0: ok = False; notes.append(f"exit {rc}: {out.strip()[:60]}")
    else:
        if rc == 0 or rc == 124: ok = False; notes.append(f"exit {rc}, wanted nonzero")
        else:
            pos = e.get("positions") or [f"{e['line']}:{e['col']}" if e.get("col") else f"{e['line']}:"]
            hit = any(re.search(r"(?<!\d)" + re.escape(p) + (r"(?!\d)" if not p.endswith(":") else r"\d+"), out) for p in pos)
            if not hit: ok = False; notes.append(f"pos {pos} not in: {out.strip()[:70]}")
            cls = e.get("class", "").replace("_", "[ _-]?")
            if cls and not re.search(cls, out, re.I): notes.append(f"class? {e['class']}")
    if rc == 0 and e.get("hint") and e["hint"] not in out: ok = False; notes.append("missing hint " + e["hint"])
    info = "n/a"
    if rc == 0 and e["verdict"] == "ok" and e.get("rows") is not None:
        irc, iout = run([BIN, "info", f] + a + ["--json"])
        try:
            j = json.loads(iout)
            info = "ok" if (j.get("rows") == e["rows"] and j.get("fields") == e["fields"]) else f"bad {j.get('rows')}x{j.get('fields')}"
            if info != "ok": ok = False; notes.append(f"info {info} want {e['rows']}x{e['fields']}")
        except Exception: pass
    rt = "n/a"
    if rc == 0 and e["verdict"] == "ok" and e.get("roundtrip"):
        o = os.path.join(tmp, name)
        crc, cout = run([BIN, "convert", f, "-o", o] + a)
        if crc != 0 or not os.path.exists(o): rt = "FAIL"; ok = False; notes.append(f"convert exit {crc}")
        elif open(o, "rb").read() == open(f, "rb").read(): rt = "ok"
        else: rt = "FAIL"; ok = False; notes.append("roundtrip differs")
    st = "PASS" if ok else ("INFO" if amb else "FAIL")
    if not ok and not amb: nfail += 1
    rows.append((name, e["verdict"], "rc=%d" % rc, info, rt, st, "; ".join(notes)))
if not rows: print("no case matches", PAT); sys.exit(2)
w = max(len(r[0]) for r in rows)
print(f"{'file'.ljust(w)}  want   got    info  rt    status  notes")
for r in rows: print(f"{r[0].ljust(w)}  {r[1]:<6} {r[2]:<6} {r[3]:<5} {r[4]:<5} {r[5]:<6}  {r[6]}")
c = lambda s: sum(1 for r in rows if r[5] == s)
print(f"\nrows={len(rows)} PASS={c('PASS')} FAIL={c('FAIL')} INFO(ambiguous)={c('INFO')}")
sys.exit(1 if nfail else 0)
