"""Seeded big-file generators. python3 -I qa/gen.py [200mb|1gb|pathological|all]  -> qa/data/ (NOT to be committed)
Rows: id,name,amount,date,active,score,note ; ~15% of notes quoted with embedded LF/CRLF/commas/doubled quotes, unicode names.
Row ids are unique, content cycles from a seeded 20k-row pool: deterministic and fast (~GB/10s)."""
import os, random, sys, time, hashlib
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
os.makedirs(OUT, exist_ok=True)
NAMES = ["Zoë", "Müller", "山田", "O'Brien", "Иван", "Ángel", "plain", "Ünal", "李雷", "Chloé", "😀 smile", "a,b"]
def q(s): return '"' + s.replace('"', '""') + '"' if any(c in s for c in ',"\r\n') else s
def pool(rng, n=20000):
    P = []
    for _ in range(n):
        note = rng.choice(["", "ok", "line1\nline2", 'he said "hi", then left', "crlf\r\nbreak", "ünï © text " * rng.randint(1, 6), "x" * rng.randint(1, 80)])
        P.append(",".join([q(rng.choice(NAMES)), "%.4f" % rng.uniform(-1e6, 1e6),
            "20%02d-%02d-%02d" % (rng.randint(0, 29), rng.randint(1, 12), rng.randint(1, 28)),
            rng.choice(["true", "false", ""]), str(rng.randint(-1000, 1000)), q(note)]).encode("utf-8") + b"\n")
    return P
def big(name, size):
    p = os.path.join(OUT, name); rng = random.Random(20261213); P = pool(rng); t = time.time()
    h = hashlib.sha256(); n = 0; i = 0
    with open(p, "wb") as f:
        hd = b"id,name,amount,date,active,score,note\n"; f.write(hd); h.update(hd); n = len(hd)
        while n < size:
            blk = b"".join(b"%d," % (i + k) + P[(i + k) % len(P)] for k in range(20000)); i += 20000
            f.write(blk); h.update(blk); n += len(blk)
    if size >= 5 * 10**9:
        open(os.path.join(OUT, name.replace(".csv", ".sha256")), "w").write(h.hexdigest() + "  " + name + "\n")
    print(f"{p}: {n/1e6:.1f} MB, {i} rows, sha256 {h.hexdigest()[:16]}, {time.time()-t:.0f}s")
def pathological(name="one_100mb_field.csv", size=100 * 1000 * 1000):
    p = os.path.join(OUT, name); rng = random.Random(7)
    chunk = ("".join(rng.choice('abcdef ,\nü"') for _ in range(1 << 16))).replace('"', '""').encode("utf-8")
    with open(p, "wb") as f:
        f.write(b'a,b\n"'); n = 5
        while n < size: f.write(chunk); n += len(chunk)
        f.write(b'",2\n')
    print(f"{p}: {os.path.getsize(p)/1e6:.1f} MB, 1 quoted field, 2 records")
w = sys.argv[1] if len(sys.argv) > 1 else "all"
if w in ("200mb", "all"): big("200mb.csv", 200 * 1000 * 1000)
if w in ("1gb", "all"): big("1gb.csv", 1000 * 1000 * 1000)
if w == "10gb":
    st = os.statvfs(OUT); free = st.f_bavail * st.f_frsize
    if free < 30 * 10**9: sys.exit(f"refuse: {free/1e9:.0f} GB free < 30 GB")
    big("10gb.csv", 10 * 1000 * 1000 * 1000)  # shared file: generate ONCE, never in "all"
if w in ("pathological", "all"): pathological()
