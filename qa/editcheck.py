"""python3 -I qa/editcheck.py plan FILE   -> prints three `--set` args (record R, col 0) on stdout, one per line
   python3 -I qa/editcheck.py verify FILE OUT -> every byte outside the 3 id cells identical, the 3 cells == EDIT1..3.
Relies on gen.py data: col 0 = sequential id (record R has id R-1); a line starting with `<digits>,` is always a record start."""
import mmap, re, sys
def offsets(m):
    n = len(m); out = []
    first = m.find(b"\n") + 1                       # record 1 (id 0)
    mid_id = 5_000_000 if n > 5 * 10**9 else 1000   # any id present in the file
    mid = m.find(b"\n%d," % mid_id) + 1
    e = n
    while True:                                     # last record start
        e = m.rfind(b"\n", 0, e)
        if e < 0: sys.exit("no last record")
        if re.match(rb"\d+,", m[e + 1:e + 24]): last = e + 1; break
    res = []
    for off in (first, mid, last):
        i = re.match(rb"\d+", m[off:off + 24]).end()
        res.append((off, i))                        # id cell = [off, off+i)
    return res
def rec(m, off):  # record number from id
    return int(re.match(rb"\d+", m[off:off + 24]).group()) + 1
if __name__ == "__main__":
    with open(sys.argv[2], "rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as m:
        offs = offsets(m)
        if sys.argv[1] == "plan":
            for k, (o, l) in enumerate(offs, 1): print(f"{rec(m, o)}:0=EDIT{k}")
        else:
            with open(sys.argv[3], "rb") as g, mmap.mmap(g.fileno(), 0, access=mmap.ACCESS_READ) as o2:
                shift, pos, B = 0, 0, 64 << 20; bad = []
                for k, (o, l) in enumerate(offs, 1):
                    while pos < o:
                        e = min(pos + B, o)
                        if m[pos:e] != o2[pos + shift:e + shift]: bad.append(f"diff in [{pos},{e}) shift {shift}")
                        pos = e
                    new = b"EDIT%d" % k
                    if o2[o + shift:o + shift + len(new)] != new: bad.append(f"cell {k} not {new!r}")
                    shift += len(new) - l; pos = o + l
                while pos < len(m):
                    e = min(pos + B, len(m))
                    if m[pos:e] != o2[pos + shift:e + shift]: bad.append(f"diff in [{pos},{e}) shift {shift}")
                    pos = e
                if len(o2) != len(m) + shift: bad.append(f"size {len(o2)} want {len(m)+shift}")
            print("VERIFY FAIL: " + "; ".join(bad[:5]) if bad else "VERIFY OK: 3 cells changed, all other bytes identical")
            sys.exit(1 if bad else 0)
