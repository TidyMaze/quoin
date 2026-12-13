//! Open benchmark. Usage: bench_open FILE [eager|lazy]. Prints one line: mode first100_ms full_ms rows errors.
//! Run under `/usr/bin/time -l` for peak RSS. Run ALONE.
use csvedit_core::{OpenOptions, Table};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::Path::new(&a[1]);
    let mode = a.get(2).map(|s| s.as_str()).unwrap_or("eager");
    let o = OpenOptions { delimiter: Some(b','), ..Default::default() };
    let t0 = Instant::now();
    match mode {
        "eager" => {
            let t = Table::open(path, &o).unwrap();
            let mut n = 0usize;
            for r in 0..t.nrows().min(100) { for c in 0..t.row_len(r) { n += t.get(r, c).len() } }
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            println!("eager first100_ms={ms:.1} full_ms={ms:.1} rows={} errors={} bytes={n}", t.nrows(), t.error_count());
        }
        "lazy" => {
            let mut t = Table::open_lazy(path, &o).unwrap();
            let mut n = 0usize;
            for r in 0..t.nrows().min(100) { for c in 0..t.row_len(r) { n += t.get(r, c).len() } }
            let first = t.nrows().min(100);
            let ms1 = t0.elapsed().as_secs_f64() * 1e3;
            t.wait_indexed();
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            if std::env::var("CSVEDIT_DBG").is_ok() { let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap(); eprintln!("rss_kb_after_index={}", String::from_utf8_lossy(&o.stdout).trim()) }
            println!("lazy first100_ms={ms1:.2} full_ms={ms:.1} rows={} errors={} bytes={n} (first={first})", t.nrows(), t.error_count());
        }
        _ => unreachable!(),
    }
}
