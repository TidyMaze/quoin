use csvedit_core::*;
use csvedit_query::*;

fn db_for(csv: &str) -> (Db, Table) {
    let t = Table::from_bytes(csv.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..OpenOptions::default() }).unwrap();
    (Db::open(&t, None).unwrap(), t)
}
fn rows(db: &Db, sql: &str) -> Vec<Vec<Option<String>>> { let r = db.query(sql).unwrap(); r.page(0, r.total_rows()).unwrap() }
fn s(v: &str) -> Option<String> { Some(v.into()) }

#[test]
fn typed_view_casts_by_our_coltype_and_never_errors() {
    let (db, t) = db_for("i,f,b,d,dt,x,e\n1,1.5,true,2020-01-31,2020-01-31 10:30:00,hello,\n2,,False,2021-02-01,2021-02-01T00:00:00,,\n3,2,TRUE,,,world,\n");
    let types: Vec<ColType> = t.column_stats().iter().map(|c| c.ty).collect();
    assert_eq!(&types[..3], [ColType::Int, ColType::Float, ColType::Bool]);
    let v = db.typed_view("t", &types).unwrap();
    assert_eq!(v, "t_typed");
    let ty = rows(&db, "SELECT column_name, data_type FROM information_schema.columns WHERE table_name = 't_typed' AND table_schema = current_schema() ORDER BY ordinal_position");
    let got: Vec<String> = ty.iter().map(|r| r[1].clone().unwrap()).collect();
    assert_eq!(got, ["BIGINT", "DOUBLE", "BOOLEAN", "DATE", "TIMESTAMP", "VARCHAR", "VARCHAR"]);
    assert_eq!(rows(&db, "SELECT sum(i), sum(f), count(*) FILTER (WHERE b) FROM t_typed"), vec![vec![s("6"), s("3.5"), s("2")]]);
    // empty cell = NULL in a typed column, text columns keep the empty string
    assert_eq!(rows(&db, "SELECT count(*) FROM t_typed WHERE f IS NULL"), vec![vec![s("1")]]);
    assert_eq!(rows(&db, "SELECT count(*) FROM t_typed WHERE x = ''"), vec![vec![s("1")]]);
    // the base table stays all text
    assert_eq!(rows(&db, "SELECT typeof(i) FROM t LIMIT 1"), vec![vec![s("VARCHAR")]]);
}

#[test]
fn a_non_conforming_cell_becomes_null_not_an_error() {
    let (db, _) = db_for("n\n1\noops\n3\n");
    db.typed_view("t", &[ColType::Int]).unwrap();
    assert_eq!(rows(&db, "SELECT sum(n), count(n), count(*) FROM t_typed"), vec![vec![s("4"), s("2"), s("3")]]);
}

#[test]
fn typed_view_arity_and_hostile_names() {
    let (db, _) = db_for("\"a\"\"b\",c d\n1,2\n");
    assert!(db.typed_view("t", &[ColType::Int]).is_err());
    assert!(db.typed_view("nope", &[ColType::Int, ColType::Int]).is_err());
    db.typed_view("t", &[ColType::Int, ColType::Float]).unwrap();
    assert_eq!(rows(&db, "SELECT \"a\"\"b\" + \"c d\" FROM t_typed"), vec![vec![s("3.0")]]);
}

fn spec(ty: ColType, locale: NumLocale, date: DateFmt) -> TypeSpec { TypeSpec { ty, locale, date } }

#[test]
fn typed_view_honours_core_locales() {
    let (db, _) = db_for("fr,en,de,plain\n\"1 234,5\",\"1,234.5\",\"1.234,5\",1234.5\n\"-2 000,25\",\"2,000\",\"2.000\",x\n");
    let a = |t| spec(t, NumLocale::PLAIN, DateFmt::Auto);
    db.typed_view_spec("t", &[spec(ColType::Float, NumLocale::FR, DateFmt::Auto), spec(ColType::Float, NumLocale::EN, DateFmt::Auto), spec(ColType::Float, NumLocale::DE, DateFmt::Auto), a(ColType::Float)]).unwrap();
    assert_eq!(rows(&db, "SELECT fr, en, de, plain FROM t_typed ORDER BY fr DESC"), vec![
        vec![s("1234.5"), s("1234.5"), s("1234.5"), s("1234.5")],
        vec![s("-2000.25"), s("2000.0"), s("2000.0"), None]]);
    // the no-break space of French exports
    let (db, _) = db_for("v\n\"1\u{a0}234,5\"\n");
    db.typed_view_spec("t", &[spec(ColType::Float, NumLocale::FR, DateFmt::Auto)]).unwrap();
    assert_eq!(rows(&db, "SELECT v FROM t_typed"), vec![vec![s("1234.5")]]);
}

#[test]
fn typed_view_honours_date_formats() {
    let (db, _) = db_for("dmy,mdy,iso,cus,dt\n31/01/2026,01/31/2026,2026-01-31,31.01.26,31/01/2026 10:30\n02-03-2026,03-02-2026,2026-03-02,02.03.26,\n");
    db.typed_view_spec("t", &[
        spec(ColType::Date, NumLocale::PLAIN, DateFmt::Dmy), spec(ColType::Date, NumLocale::PLAIN, DateFmt::Mdy),
        spec(ColType::Date, NumLocale::PLAIN, DateFmt::Iso), spec(ColType::Date, NumLocale::PLAIN, DateFmt::Custom("%d.%m.%y".into())),
        spec(ColType::Datetime, NumLocale::PLAIN, DateFmt::Dmy)]).unwrap();
    let r = rows(&db, "SELECT CAST(dmy AS VARCHAR), CAST(mdy AS VARCHAR), CAST(iso AS VARCHAR), CAST(cus AS VARCHAR), CAST(dt AS VARCHAR) FROM t_typed ORDER BY iso");
    assert_eq!(r[0], vec![s("2026-01-31"), s("2026-01-31"), s("2026-01-31"), s("2026-01-31"), s("2026-01-31 10:30:00")]);
    assert_eq!(r[1], vec![s("2026-03-02"), s("2026-03-02"), s("2026-03-02"), s("2026-03-02"), None]);
}
