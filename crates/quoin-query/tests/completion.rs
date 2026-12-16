//! Acceptance tests C1-C20 of design/sql-join.md 7.1, plus diagnostics, snippets and timing.
use quoin_core::ColType;
use quoin_query::completion::*;
use quoin_query::Db;
use std::sync::OnceLock;

fn col(n: &str, ty: ColType) -> ColInfo { ColInfo { name: n.into(), ty, top_values: vec![] } }
fn schema(customers_invalid: bool) -> Schema {
    let mut status = col("status", ColType::Text);
    status.top_values = vec![("paid".into(), 50), ("pending".into(), 30), ("refund".into(), 5)];
    let orders = TableInfo { name: "orders".into(), invalid: None, columns: vec![col("id", ColType::Int), col("ts", ColType::Date), col("user", ColType::Text), col("country", ColType::Text), col("amount", ColType::Float), status, col("note", ColType::Text)] };
    let customers = TableInfo { name: "customers".into(), invalid: customers_invalid.then(|| "3 erreurs strictes".to_string()), columns: if customers_invalid { vec![] } else { vec![col("id", ColType::Int), col("name", ColType::Text), col("country", ColType::Text)] } };
    Schema { tables: vec![orders, customers], version: 1 }
}
fn catalog() -> &'static Catalog { static C: OnceLock<Catalog> = OnceLock::new(); C.get_or_init(|| Catalog::from_db(&Db::new().unwrap()).unwrap()) }
fn engine(customers_invalid: bool) -> Engine {
    let mut e = Engine::new(schema(customers_invalid), catalog().clone());
    e.set_history(&[
        HistoryEntry { text: "SELECT country, count(*) FROM orders GROUP BY country".into(), uses: 5, age_days: 0.0 },
        HistoryEntry { text: "SELECT amount FROM orders WHERE amount > 10".into(), uses: 9, age_days: 0.0 },
    ]);
    e
}
/// `[]` marks the caret.
fn at(e: &Engine, s: &str) -> Completions { let i = s.find("[]").expect("caret"); e.complete(&s.replacen("[]", "", 1), i) }
fn labels(c: &Completions, n: usize) -> Vec<String> { c.items.iter().take(n).map(|i| i.label.clone()).collect() }

#[test] fn c1_after_from() {
    let r = at(&engine(false), "SELECT * FROM []");
    assert_eq!(labels(&r, 3), ["orders", "customers", "read_csv("]);
    assert!(r.items.iter().all(|i| matches!(i.kind, Kind::Table | Kind::Function)));
}
#[test] fn c2_from_prefix() {
    let r = at(&engine(false), "SELECT * FROM o[]");
    assert_eq!(r.items[0].label, "orders");
    assert!(r.items.iter().all(|i| i.kind == Kind::Table), "no keywords, columns or functions");
    assert_eq!(r.replace, (14, 15));
}
#[test] fn c3_select_list() { assert_eq!(labels(&at(&engine(false), "SELECT [] FROM orders"), 5), ["*", "amount", "country", "id", "note"]); }
#[test] fn c4_cou() {
    let r = at(&engine(false), "SELECT cou[] FROM orders");
    assert_eq!(labels(&r, 3), ["country", "count(", "count_if("]);
    assert!(r.items.iter().filter(|i| i.kind == Kind::Column).all(|i| i.label == "country"), "customers.country is not in scope");
    assert!(r.items.iter().filter(|i| i.kind == Kind::Column).count() == 1);
}
#[test] fn c5_where_prefix() {
    let r = at(&engine(false), "SELECT * FROM orders WHERE am[]");
    assert_eq!(r.items[0].label, "amount");
    assert!(r.items.iter().skip(1).all(|i| i.kind != Kind::Column), "no other column");
    assert!(r.items.iter().all(|i| !i.label.starts_with("avg")), "aggregates are illegal in WHERE and are not offered");
}
#[test] fn c6_numeric_operators() { assert_eq!(labels(&at(&engine(false), "SELECT * FROM orders WHERE amount []"), 5), ["=", "<>", "<", "<=", ">"]); }
#[test] fn c7_text_operators() {
    let r = at(&engine(false), "SELECT * FROM orders WHERE country []");
    assert_eq!(labels(&r, 5), ["=", "<>", "LIKE", "ILIKE", "IN"]);
    let n = at(&engine(false), "SELECT * FROM orders WHERE amount []");
    assert!(!n.items.iter().any(|i| i.label == "LIKE"), "no LIKE on a numeric column");
}
#[test] fn c8_after_operator() {
    let r = at(&engine(false), "SELECT * FROM orders WHERE amount > []");
    assert_eq!(labels(&r, 4), ["amount", "id", "round(", "abs("]);
    let fit: Vec<_> = r.items.iter().take(2).map(|i| i.score.type_fit).collect();
    assert_eq!(fit, [2, 2]);
}
#[test] fn c9_dot() { assert_eq!(labels(&at(&engine(false), "SELECT o.[] FROM orders o"), 5), ["*", "amount", "country", "id", "note"]); }
#[test] fn c10_inside_fn() {
    let r = at(&engine(false), "SELECT round([] FROM orders");
    let h = r.hint.clone().expect("param hint");
    assert!(h.signature.starts_with("round(") && h.signature.contains("DOUBLE"), "{}", h.signature);
    assert_eq!(h.active, 0);
    assert_eq!(labels(&r, 2), ["amount", "id"]);
    assert_eq!(r.items[2].kind, Kind::Function);
}
#[test] fn c10b_second_param_is_active() {
    let r = at(&engine(false), "SELECT round(amount, [] FROM orders");
    assert_eq!(r.hint.unwrap().active, 1);
}
#[test] fn c11_join_on_dot() { assert_eq!(labels(&at(&engine(false), "SELECT * FROM orders o JOIN customers c ON o.[]"), 5), ["id", "country", "amount", "note", "status"]); }
#[test] fn c12_group_by() { assert_eq!(labels(&at(&engine(false), "SELECT country FROM orders GROUP BY []"), 5), ["country", "amount", "id", "note", "status"]); }
#[test] fn c13_order_by_alias() { assert_eq!(labels(&at(&engine(false), "SELECT sum(amount) AS total FROM orders ORDER BY []"), 5), ["total", "amount", "country", "id", "note"]); }
#[test] fn c14_string_values() {
    let r = at(&engine(false), "SELECT * FROM orders WHERE status = '[]'");
    assert_eq!(labels(&r, 4), ["paid", "pending", "refund"]);
    assert_eq!(r.items[0].detail, "50×");
    let p = at(&engine(false), "SELECT * FROM orders WHERE status = 'pe[]'");
    assert_eq!(labels(&p, 5), ["pending"]);
    let base = "SELECT * FROM orders WHERE status = '".len();
    assert_eq!(p.replace, (base, base + 2));
}
#[test] fn c14b_value_with_quote_is_escaped() {
    let mut e = engine(false);
    e.schema.tables[0].columns[3].top_values = vec![("l'été".into(), 3)];
    let r = at(&e, "SELECT * FROM orders WHERE country = '[]'");
    assert_eq!(r.items[0].insert, "l''été");
}
#[test] fn c15_snippet_at_start() {
    let r = at(&engine(false), "gro[]");
    assert_eq!(r.items[0].label, "groupby");
    assert_eq!(r.items[0].kind, Kind::Snippet);
    assert!(r.items.iter().all(|i| i.kind == Kind::Snippet));
    let it = &r.items[0];
    assert_eq!(it.insert, "SELECT , count(*) AS n FROM  GROUP BY  ORDER BY n DESC;");
    assert_eq!(it.snippet_stops, [7, it.insert.find("FROM ").unwrap() + 5]);
    assert_eq!(it.cursor_after, Some(7));
}
#[test] fn c15b_after_semicolon_is_a_new_statement() {
    let r = at(&engine(false), "SELECT 1; sel[]");
    assert_eq!(r.items[0].label, "SELECT");
    assert_eq!(r.replace, (10, 13));
}
#[test] fn c16_typo() {
    let r = at(&engine(false), "SELECT ctry[] FROM orders");
    assert_eq!(labels(&r, 5), ["country"]);
}
#[test] fn c17_uppercase_prefix() {
    let r = at(&engine(false), "SELECT COUNT[]");
    assert_eq!(r.items[0].label, "count(");
    assert!(r.items.iter().take(4).all(|i| i.label.starts_with("count")), "{:?}", labels(&r, 5));
    assert!(r.items.iter().any(|i| i.label == "count_if("));
}
#[test] fn c18_comment() {
    assert!(at(&engine(false), "-- co[]").items.is_empty());
    assert!(at(&engine(false), "SELECT 1 /* co[] */").items.is_empty());
}
#[test] fn c19_invalid_file_listed_disabled() {
    let r = at(&engine(true), "SELECT * FROM []");
    assert_eq!(labels(&r, 2), ["orders", "customers"]);
    assert!(r.items[0].disabled.is_none());
    assert_eq!(r.items[1].disabled.as_deref(), Some("3 erreurs strictes"));
}
#[test] fn c20_cast_types() { assert_eq!(labels(&at(&engine(false), "SELECT amount::[] FROM orders"), 5), ["DOUBLE", "BIGINT", "VARCHAR", "DECIMAL", "FLOAT"]); }

#[test] fn match_ranges_mark_the_typed_letters() {
    let r = at(&engine(false), "SELECT cou[] FROM orders");
    assert_eq!(r.items[0].match_ranges, [(0, 3)]);
    let r = at(&engine(false), "SELECT ctry[] FROM orders");
    assert_eq!(r.items[0].match_ranges, [(0, 1), (4, 5), (5, 6), (6, 7)].iter().map(|x| *x).fold(vec![], |mut v: Vec<(usize, usize)>, x| { match v.last_mut() { Some(l) if l.1 == x.0 => l.1 = x.1, _ => v.push(x) } v }));
}
#[test] fn caret_in_the_middle_of_a_statement_uses_the_whole_statement_for_scope() {
    // FROM is below the caret; the second statement does not leak into the first
    let r = at(&engine(false), "SELECT [] FROM orders; SELECT * FROM customers");
    assert!(r.items.iter().any(|i| i.label == "amount") && !r.items.iter().any(|i| i.label == "name"));
}
#[test] fn hostile_names_are_quoted_on_insert() {
    let mut e = engine(false);
    e.schema.tables[0].columns.push(col("my col", ColType::Text));
    e.schema.tables[0].columns.push(col("select", ColType::Text));
    let r = at(&e, "SELECT [] FROM orders");
    assert_eq!(r.items.iter().find(|i| i.label == "my col").unwrap().insert, "\"my col\"");
    assert_eq!(r.items.iter().find(|i| i.label == "select").unwrap().insert, "\"select\"");
}
#[test] fn never_panics_on_any_prefix_of_hostile_text() {
    let e = engine(false);
    let text = "WITH x AS (SELECT é, \"a\"\"b\" FROM orders o JOIN customers c ON o.id = c.id) SELECT round(amount, 2) /* c */ -- k\n FROM x WHERE status = 'a''b' AND country IN ('x', ::";
    for i in 0..=text.len() { if text.is_char_boundary(i) { let _ = e.complete(text, i); } }
    let _ = e.diagnose(text);
    let _ = e.complete("", 0);
    let _ = e.complete("'", 1);
}

// ---------- diagnostics ----------
fn diag(s: &str) -> Vec<Diagnostic> { engine(false).diagnose(s) }
#[test] fn d1_unknown_column_did_you_mean() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let d = diag("SELECT ctry FROM orders");
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].code, d[0].severity), ("unknown_column", Severity::Error));
    assert_eq!(d[0].message, "Colonne inconnue « ctry ». Vouliez-vous dire « country » ?");
    assert_eq!(d[0].fix.as_deref(), Some("country"));
    assert_eq!((d[0].start, d[0].end), (7, 11));
    let d = diag("SELECT countri FROM orders");
    assert_eq!(d[0].fix.as_deref(), Some("country"));
}
#[test] fn d2_unknown_table() {
    let d = diag("SELECT * FROM ordres");
    assert_eq!(d[0].code, "unknown_table");
    assert_eq!(d[0].fix.as_deref(), Some("orders"));
}
#[test] fn d3_ambiguous_column() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let d = diag("SELECT country FROM orders o JOIN customers c ON o.id = c.id");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!((d[0].code, d[0].message.as_str()), ("ambiguous_column", "Colonne ambiguë: préfixer par o. ou c."));
}
#[test] fn d4_type_mismatch() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let d = diag("SELECT * FROM orders WHERE amount > 'abc'");
    assert_eq!((d[0].code, d[0].severity), ("type_mismatch", Severity::Warning));
    assert_eq!(d[0].message, "amount est numérique (Float); 'abc' est du texte.");
    assert!(diag("SELECT * FROM orders WHERE amount > '12.5'").is_empty());
    let d = diag("SELECT sum(status) FROM orders");
    assert_eq!((d[0].code, d[0].message.as_str()), ("agg_type", "sum attend un nombre, status est du texte."));
}
#[test] fn d5_valid_queries_have_no_diagnostics() {
    for q in [
        "SELECT country, count(*) AS n, round(sum(amount), 2) AS total FROM orders WHERE status = 'paid' GROUP BY country ORDER BY n DESC",
        "SELECT o.id, c.name FROM orders o JOIN customers c ON o.id = c.id",
        "SELECT * FROM orders ORDER BY amount DESC LIMIT 10",
        "SELECT amount::DOUBLE, DATE '2020-01-01', current_date FROM orders",
        "SELECT * FROM read_csv('x.csv')",
        "SELECT \"user\" FROM orders",
    ] { assert!(diag(q).is_empty(), "{q}: {:?}", diag(q)); }
}
#[test] fn d6_invalid_file_reference() {
    let d = engine(true).diagnose("SELECT * FROM customers");
    assert_eq!(d[0].code, "invalid_table");
    assert!(d[0].message.contains("Repair"), "{}", d[0].message);
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let d = engine(true).diagnose("SELECT * FROM customers");
    assert!(d[0].message.contains("Réparer"), "{}", d[0].message);
}
#[test] fn d7_qualified_unknown_column_and_alias() {
    let d = diag("SELECT o.ctry FROM orders o");
    assert_eq!((d[0].code, d[0].fix.as_deref()), ("unknown_column", Some("country")));
    let d = diag("SELECT x.id FROM orders o");
    assert_eq!(d[0].code, "unknown_table");
}
#[test] fn d8_subselect_gets_no_column_diagnostics() { assert!(diag("SELECT * FROM (SELECT zzz FROM orders) q WHERE zzz > 1").is_empty()); }

// ---------- catalog and timing ----------
#[test] fn catalog_has_signatures_from_duckdb() {
    let c = catalog();
    assert!(c.fns.len() > 300, "{}", c.fns.len());
    let r = c.get("round").unwrap();
    assert!(r.signature().starts_with("round(") && r.signature().contains("->"), "{}", r.signature());
    assert!(c.get("sum").unwrap().aggregate && !c.get("lower").unwrap().aggregate);
    assert_eq!(Cat::of_duck("VARCHAR"), Cat::Text);
    assert_eq!(Cat::of_duck("INTERVAL"), Cat::Date);
    assert_eq!(Cat::of_duck("DECIMAL(18,3)"), Cat::Num);
}
#[test] fn keystroke_budget_5ms_on_cached_schema() {
    let e = engine(false);
    let q = "SELECT country, count(*) AS n, round(sum(amount), 2) AS total FROM orders o JOIN customers c ON o.id = c.id WHERE status = 'paid' AND amount > 10 GROUP BY country ORDER BY ";
    let mut worst = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    let n = 200;
    for k in 0..n {
        let text = format!("{q}{}", ["", "to", "cou", "am"][k % 4]);
        let t0 = std::time::Instant::now();
        let r = e.complete(&text, text.len());
        let dt = t0.elapsed();
        assert!(!r.items.is_empty());
        worst = worst.max(dt); total += dt;
    }
    eprintln!("completion: mean {:?}, worst {:?} over {n} keystrokes, {} catalog fns, profile {}", total / n as u32, worst, e.catalog.fns.len(), if cfg!(debug_assertions) { "debug" } else { "release" });
    // debug builds are ~10x slower: the 5 ms budget is asserted on release builds, a loose bound on debug
    let budget = if cfg!(debug_assertions) { 60 } else { 5 };
    assert!(worst.as_millis() < budget, "worst {worst:?}");
}

#[test]
fn from_table_sampled_types_and_values_from_the_head_only() {
    let mut csv = String::from("id,name\n");
    for i in 0..200 { if i < 50 { csv.push_str(&format!("{},n{}\n", i, i % 3)) } else { csv.push_str(&format!("x{},n{}\n", i, i % 3)) } }
    let t = quoin_core::Table::from_bytes(csv.into_bytes(), &quoin_core::OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let full = quoin_query::completion::TableInfo::from_table("t", &t, 50);
    let samp = quoin_query::completion::TableInfo::from_table_sampled("t", &t, 50);
    assert_ne!(full.columns[0].ty, samp.columns[0].ty, "full scan sees 'oops', the sample does not");
    assert_eq!(samp.columns[1].top_values.len(), 3);
}
