use csvedit_core::*;
use csvedit_query::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn mem(csv: &str) -> Table { Table::from_bytes(csv.as_bytes().to_vec(), &opts()).unwrap() }
fn s(v: &str) -> Option<String> { Some(v.to_string()) }
fn all(rt: &ResultTable) -> Vec<Vec<Option<String>>> { rt.page(0, rt.total_rows()).unwrap() }
fn rows(v: &[&[&str]]) -> Vec<Vec<Option<String>>> { v.iter().map(|r| r.iter().map(|c| s(c)).collect()).collect() }

const SALES: &str = "region,product,qty,price\nEU,apple,3,1.5\nEU,pear,2,2\nUS,apple,10,1.5\nUS,apple,5,1.5\nUS,pear,,2\nAS,fig,1,x\n";

#[test]
fn group_by_count_sum_avg_min_max() {
    let db = Db::open(&mem(SALES), None).unwrap();
    let r = db.group_by("t", &["region"], &[(Agg::Count, "*"), (Agg::Sum, "qty"), (Agg::Avg, "qty"), (Agg::Min, "qty"), (Agg::Max, "qty")]).unwrap();
    assert_eq!(r.columns(), ["region", "count_star", "sum_qty", "avg_qty", "min_qty", "max_qty"]);
    // ordered by key; numeric aggregates parse the text (non-numeric/empty ignored, never an error)
    assert_eq!(all(&r), rows(&[&["AS", "1", "1.0", "1.0", "1.0", "1.0"], &["EU", "2", "5.0", "2.5", "2.0", "3.0"], &["US", "3", "15.0", "7.5", "5.0", "10.0"]]));
}

#[test]
fn group_by_unknown_column_and_hostile_name() {
    let db = Db::open(&mem("\"a\"\"b\",c\n1,2\n1,3\n"), None).unwrap();
    assert!(matches!(db.group_by("t", &["nope"], &[]), Err(QueryError::NoColumn(_))));
    let r = db.group_by("t", &["a\"b"], &[(Agg::Sum, "c")]).unwrap();
    assert_eq!(all(&r), rows(&[&["1", "5.0"]]));
}

#[test]
fn pivot_sum_by_two_dimensions() {
    let db = Db::open(&mem(SALES), None).unwrap();
    let r = db.pivot("t", &["region"], "product", Agg::Sum, "qty").unwrap();
    assert_eq!(r.columns(), ["region", "apple", "fig", "pear"]);
    assert_eq!(all(&r), vec![
        vec![s("AS"), None, s("1.0"), None],
        vec![s("EU"), s("3.0"), None, s("2.0")],
        vec![s("US"), s("15.0"), None, None]]);
}

#[test]
fn pivot_with_hostile_values_cannot_inject() {
    let db = Db::open(&mem("k,p,v\n1,\"x') OR 1=1 --\",5\n1,\"y\"\"z\",6\n"), None).unwrap();
    let r = db.pivot("t", &["k"], "p", Agg::Sum, "v").unwrap();
    assert_eq!(r.columns(), ["k", "x') OR 1=1 --", "y\"z"]);
    assert_eq!(all(&r), rows(&[&["1", "5.0", "6.0"]]));
}

#[test]
fn stats_per_column() {
    let db = Db::open(&mem(SALES), None).unwrap();
    let r = db.stats("t").unwrap();
    assert_eq!(r.columns(), ["column", "count", "empty", "distinct", "numeric", "min", "max", "mean", "stddev", "median"]);
    let v = all(&r);
    let qty = v.iter().find(|x| x[0] == s("qty")).unwrap();
    // 5 non-empty, 1 empty, 4 distinct; 5 numeric; mean 4.2; median 3
    assert_eq!(&qty[1..8], &[s("6"), s("1"), s("5"), s("5"), s("1.0"), s("10.0"), s("4.2")][..]);
    assert_eq!(qty[9], s("3.0"));
    let region = v.iter().find(|x| x[0] == s("region")).unwrap();
    assert_eq!(&region[1..5], &[s("6"), s("0"), s("3"), s("0")][..]);
    assert_eq!(region[5], s("AS"), "text min is lexicographic");
    assert_eq!(region[7], None, "no mean for text");
    assert_eq!(v.len(), 4);
}

fn keyed_a() -> Table { mem("id,name,city\n1,Ann,Paris\n2,Bob,Rome\n3,Cy,Oslo\n") }
fn keyed_b() -> Table { mem("id,name,city\n2,Bob,Rome\n3,Cyril,Oslo\n4,Di,Lima\n") }

#[test]
fn join_inner_left_full() {
    let db = Db::new().unwrap();
    db.register("a", &keyed_a(), None).unwrap();
    db.register("b", &keyed_b(), None).unwrap();
    let r = db.join("a", "b", &["id"], JoinKind::Inner).unwrap();
    assert_eq!(r.columns(), ["id", "name", "city", "b.name", "b.city"]);
    assert_eq!(all(&r), rows(&[&["2", "Bob", "Rome", "Bob", "Rome"], &["3", "Cy", "Oslo", "Cyril", "Oslo"]]));
    assert_eq!(db.join("a", "b", &["id"], JoinKind::Left).unwrap().total_rows(), 3);
    let full = db.join("a", "b", &["id"], JoinKind::Full).unwrap();
    assert_eq!(full.total_rows(), 4);
    assert_eq!(all(&full)[3][0], s("4"), "key of a right-only row comes from b");
}

#[test]
fn diff_by_key_added_removed_changed() {
    let db = Db::new().unwrap();
    db.register("a", &keyed_a(), None).unwrap();
    db.register("b", &keyed_b(), None).unwrap();
    let r = db.diff("a", "b", &["id"]).unwrap();
    assert_eq!(r.columns(), ["status", "id", "changed", "name (a)", "name (b)", "city (a)", "city (b)"]);
    assert_eq!(all(&r), vec![
        vec![s("removed"), s("1"), s(""), s("Ann"), None, s("Paris"), None],
        vec![s("changed"), s("3"), s("name"), s("Cy"), s("Cyril"), s("Oslo"), s("Oslo")],
        vec![s("added"), s("4"), s(""), None, s("Di"), None, s("Lima")]]);
    let same = db.diff("a", "a", &["id"]).unwrap();
    assert_eq!(same.total_rows(), 0);
}

#[test]
fn diff_composite_key_and_duplicate_key_refused() {
    let db = Db::new().unwrap();
    db.register("a", &mem("k1,k2,v\n1,a,x\n1,b,y\n"), None).unwrap();
    db.register("b", &mem("k1,k2,v\n1,a,x\n1,b,z\n"), None).unwrap();
    assert_eq!(all(&db.diff("a", "b", &["k1", "k2"]).unwrap()).len(), 1);
    assert!(matches!(db.diff("a", "b", &["k1"]), Err(QueryError::DuplicateKey { .. })));
    assert!(matches!(db.diff("a", "b", &["zz"]), Err(QueryError::NoColumn(_))));
    db.register("c", &mem("k1,other\n1,q\n"), None).unwrap();
    assert!(matches!(db.diff("a", "c", &["k1"]), Err(QueryError::NoColumn(_))), "columns must match for a diff");
}

#[test]
fn join_diff_refuse_bad_files_at_register() {
    let bad = Table::from_bytes(b"a,b\n1\n".to_vec(), &opts()).unwrap();
    assert!(matches!(Db::new().unwrap().register("a", &bad, None), Err(QueryError::Invalid { .. })));
}

#[test]
fn group_by_count_distinct_median_stddev_first_last() {
    let db = Db::open(&mem(SALES), None).unwrap();
    let r = db.group_by("t", &["region"], &[(Agg::CountDistinct, "product"), (Agg::Median, "qty"), (Agg::Stddev, "qty"), (Agg::First, "product"), (Agg::Last, "product")]).unwrap();
    assert_eq!(r.columns(), ["region", "count_distinct_product", "median_qty", "stddev_qty", "first_product", "last_product"]);
    let g = all(&r);
    assert_eq!(g[0], vec![s("AS"), s("1"), s("1.0"), None, s("fig"), s("fig")]); // stddev of one value is NULL
    assert_eq!(g[1][..4], [s("EU"), s("2"), s("2.5"), s("0.7071067811865476")]);
    assert_eq!(g[1][4..], [s("apple"), s("pear")]);
    assert_eq!(g[2][..3], [s("US"), s("2"), s("7.5")]); // the empty qty is ignored; distinct counts non-empty values only
    assert_eq!(g[2][4..], [s("apple"), s("pear")]);
}
#[test]
fn count_distinct_ignores_empty_and_pivot_accepts_new_aggregates() {
    let db = Db::open(&mem("k,p,v\na,x,1\na,x,\na,y,3\nb,x,1\nb,y,1\n"), None).unwrap();
    let r = db.group_by("t", &["k"], &[(Agg::CountDistinct, "v")]).unwrap();
    assert_eq!(all(&r), rows(&[&["a", "2"], &["b", "1"]]));
    let r = db.pivot("t", &["k"], "p", Agg::CountDistinct, "v").unwrap();
    assert_eq!(all(&r), rows(&[&["a", "1", "1"], &["b", "1", "1"]]));
    assert!(db.group_by("t", &["k"], &[(Agg::Median, "*")]).is_err(), "* only for count");
}

/// Numeric keys come out in numeric order (2 before 10), not as text (10 before 2); text keys follow the numbers.
#[test]
fn diff_orders_numeric_keys_numerically() {
    let db = Db::new().unwrap();
    db.register("a", &mem("id,v\n10,x\n2,x\n1,x\nabc,x\n"), None).unwrap();
    db.register("b", &mem("id,v\n"), None).unwrap();
    let ids: Vec<_> = all(&db.diff("a", "b", &["id"]).unwrap()).into_iter().map(|r| r[1].clone()).collect();
    assert_eq!(ids, vec![s("1"), s("2"), s("10"), s("abc")]);
}

// ---- spilling plans for big tables (forced on small files through the test hook) ----
fn on_disk(csv: &str) -> (tempfile::TempDir, Db) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("t.csv");
    std::fs::write(&p, csv).unwrap();
    let t = Table::open(&p, &opts()).unwrap();
    let db = Db::new().unwrap();
    assert_eq!(db.register("t", &t, Some(&p)).unwrap(), LoadPath::ReadCsv);
    (d, db)
}

#[test]
fn big_median_group_by_equals_the_plain_plan() {
    let mut csv = String::from("g,h,v,w\n");
    for i in 0..300 { csv.push_str(&format!("{},{},{},{}\n", ["a", "b", "", "c"][i % 4], i % 2, if i % 7 == 0 { String::new() } else { ((i * 37) % 101).to_string() }, if i % 4 == 3 { "x".to_string() } else { i.to_string() })); }
    let (_d, db) = on_disk(&csv);
    for (keys, aggs) in [
        (vec!["g"], vec![(Agg::Count, "*"), (Agg::Median, "v"), (Agg::Sum, "w"), (Agg::Median, "w")]),
        (vec!["g", "h"], vec![(Agg::Median, "v")]),
        (vec![], vec![(Agg::Median, "v"), (Agg::Count, "*")]),
        (vec![], vec![(Agg::Median, "g")]),
    ] {
        db.set_big_table_bytes(u64::MAX);
        let plain = db.group_by("t", &keys, &aggs).unwrap();
        db.set_big_table_bytes(0);
        let big = db.group_by("t", &keys, &aggs).unwrap();
        assert_eq!(plain.columns(), big.columns());
        assert_eq!(all(&plain), all(&big), "{keys:?} {aggs:?}");
    }
}

#[test]
fn big_diff_equals_the_plain_plan_and_still_rejects_duplicate_keys() {
    let a = "id,x,y\n1,a,b\n2,c,d\n3,e,f\n4,,g\n";
    let b = "id,x,y\n1,a,b\n2,c,D\n4,,g\n5,z,z\n";
    let (_d1, db) = on_disk(a);
    let (_d2, db2) = on_disk(b);
    let _ = db2;
    let dir = tempfile::tempdir().unwrap();
    let pb = dir.path().join("b.csv");
    std::fs::write(&pb, b).unwrap();
    let tb = Table::open(&pb, &opts()).unwrap();
    db.register("b", &tb, Some(&pb)).unwrap();
    db.set_big_table_bytes(u64::MAX);
    let plain = db.diff("t", "b", &["id"]).unwrap();
    db.set_big_table_bytes(0);
    let big = db.diff("t", "b", &["id"]).unwrap();
    assert_eq!(plain.columns(), big.columns());
    assert_eq!(all(&plain), all(&big));
    assert_eq!(big.total_rows(), 3); // 2 changed, 3 removed, 5 added
    let dup = dir.path().join("d.csv");
    std::fs::write(&dup, "id,x,y\n1,a,b\n1,c,d\n").unwrap();
    let td = Table::open(&dup, &opts()).unwrap();
    db.register("d", &td, Some(&dup)).unwrap();
    assert!(matches!(db.diff("d", "b", &["id"]), Err(QueryError::DuplicateKey { .. })));
}

/// DuckDB 2.0.1 pushed a shared TRY_CAST into read_csv as a strict type and failed on the first non-numeric cell (common_subexpressions).
#[test]
fn two_numeric_aggregates_of_a_text_column_survive_a_non_numeric_cell() {
    let (_d, db) = on_disk("g,w\na,1\nb,x\nc,3\n");
    let r = db.query("SELECT g, sum(TRY_CAST(w AS DOUBLE)) s, avg(TRY_CAST(w AS DOUBLE)) a FROM t GROUP BY g ORDER BY g").unwrap();
    assert_eq!(all(&r), rows(&[&["a", "1.0", "1.0"], &["c", "3.0", "3.0"]]).into_iter().take(1).chain([vec![s("b"), None, None], vec![s("c"), s("3.0"), s("3.0")]]).collect::<Vec<_>>());
    let g = db.group_by("t", &[], &[(Agg::Sum, "w"), (Agg::Avg, "w")]).unwrap();
    assert_eq!(all(&g), rows(&[&["4.0", "2.0"]]));
}

#[test]
fn join_keeps_only_the_chosen_columns_and_streams_to_a_file() {
    let db = Db::new().unwrap();
    db.register("a", &keyed_a(), None).unwrap();
    db.register("b", &keyed_b(), None).unwrap();
    // key always kept; a keeps `city`, b keeps `name`
    let r = db.join_columns("a", "b", &["id"], JoinKind::Inner, Some(&["city"]), Some(&["name"])).unwrap();
    assert_eq!(r.columns(), ["id", "city", "b.name"]);
    assert_eq!(all(&r), rows(&[&["2", "Rome", "Bob"], &["3", "Oslo", "Cyril"]]));
    // None keeps every column (same as `join`); an empty list keeps the key only
    assert_eq!(db.join_columns("a", "b", &["id"], JoinKind::Inner, None, None).unwrap().columns(), db.join("a", "b", &["id"], JoinKind::Inner).unwrap().columns());
    assert_eq!(db.join_columns("a", "b", &["id"], JoinKind::Inner, Some(&[]), Some(&[])).unwrap().columns(), ["id"]);
    // an unknown column is refused by name
    assert!(matches!(db.join_columns("a", "b", &["id"], JoinKind::Inner, Some(&["nope"]), None), Err(QueryError::NoColumn(c)) if c.contains("nope")));
    // streamed straight to a CSV, nothing materialised
    let d = std::env::temp_dir().join(format!("quoin-jf-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join("j.csv");
    db.join_to_csv("a", "b", &["id"], JoinKind::Full, Some(&["city"]), Some(&[]), &out).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text.lines().next().unwrap(), "id,city");
    assert_eq!(text.lines().count(), 5, "header + 4 rows of the full join: {text}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_grace_join_of_a_big_table_gives_the_same_rows_as_the_plain_join() {
    for kind in [JoinKind::Inner, JoinKind::Left, JoinKind::Full] {
        let db = Db::new().unwrap();
        db.register("a", &keyed_a(), None).unwrap();
        db.register("b", &keyed_b(), None).unwrap();
        let d = std::env::temp_dir().join(format!("quoin-gj-{}-{:?}", std::process::id(), kind as u8));
        std::fs::create_dir_all(&d).unwrap();
        let plain = d.join("plain.csv");
        db.join_to_csv("a", "b", &["id"], kind, Some(&["city"]), Some(&["name"]), &plain).unwrap();
        let big = d.join("big.csv");
        unsafe { std::env::set_var("QUOIN_PARQUET_CACHE", "off") } // these tests make no cache files
        db.set_big_table_bytes(0); // forces the grace plan only for file-backed tables: write real files
        let (fa, fb) = (d.join("a.csv"), d.join("b.csv"));
        std::fs::write(&fa, "id,name,city\n1,Ann,Paris\n2,Bob,Rome\n3,Cy,Oslo\n").unwrap();
        std::fs::write(&fb, "id,name,city\n2,Bob,Rome\n3,Cyril,Oslo\n4,Di,Lima\n").unwrap();
        let t = |p: &std::path::Path| Table::open(p, &opts()).unwrap();
        db.register("fa", &t(&fa), Some(&fa)).unwrap();
        db.register("fb", &t(&fb), Some(&fb)).unwrap();
        assert!(db.is_big("fa"), "file-backed with a zero threshold counts as big");
        db.join_to_csv("fa", "fb", &["id"], kind, Some(&["city"]), Some(&["name"]), &big).unwrap();
        let norm = |p: &std::path::Path| { let s = std::fs::read_to_string(p).unwrap(); let mut l: Vec<String> = s.lines().map(String::from).collect(); let h = l.remove(0); l.sort(); (h, l) };
        let (hp, lp) = norm(&plain);
        let (hb, lb) = norm(&big);
        assert_eq!(hp, "id,city,b.name");
        assert_eq!(hb, "id,city,fb.name", "header of the grace file (the prefix is the table name)");
        assert_eq!(lp, lb, "same rows for {:?}", kind as u8);
        assert!(!d.join("big.csv.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
