//! T38: diagnostics and completion details speak English by default (ADR 0031); French is the option.
use quoin_core::lang::{set_lang, Lang};
use quoin_query::completion::{Catalog, ColInfo, Engine, Schema, TableInfo};
use std::sync::Mutex;
static LANG: Mutex<()> = Mutex::new(());

fn engine() -> Engine {
    let col = |n: &str, ty| ColInfo { name: n.into(), ty, top_values: vec![] };
    let t = TableInfo { name: "orders".into(), invalid: None, columns: vec![col("country", quoin_core::ColType::Text), col("amount", quoin_core::ColType::Float)] };
    let catalog = Catalog::from_db(&quoin_query::Db::new().unwrap()).unwrap();
    Engine::new(Schema { tables: vec![t], version: 1 }, catalog)
}

#[test]
fn messages_follow_the_language() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    set_lang(Lang::En);
    let d = engine().diagnose("SELECT ctry FROM orders");
    assert_eq!(d[0].message, "Unknown column \"ctry\". Did you mean \"country\"?");
    let d = engine().diagnose("SELECT * FROM orders WHERE amount > 'abc'");
    assert_eq!(d[0].message, "amount is numeric (Float); 'abc' is text.");
    set_lang(Lang::Fr);
    let d = engine().diagnose("SELECT ctry FROM orders");
    assert_eq!(d[0].message, "Colonne inconnue « ctry ». Vouliez-vous dire « country » ?");
    set_lang(Lang::En);
}
