//! T42: every colour the UI paints comes from the Palette (design/tokens.toml, checked by check_contrast.py), never from an egui
//! named colour such as Color32::LIGHT_RED (#ff8080 on the light theme's white is 2.4:1). Only theme.rs builds colours.
#[test]
fn no_source_file_paints_with_an_egui_named_colour() {
    let named = ["LIGHT_RED", "RED", "DARK_RED", "LIGHT_GREEN", "GREEN", "DARK_GREEN", "YELLOW", "LIGHT_YELLOW", "KHAKI", "GOLD", "ORANGE", "BROWN",
        "LIGHT_BLUE", "BLUE", "DARK_BLUE", "GRAY", "LIGHT_GRAY", "DARK_GRAY", "WHITE", "BLACK"];
    let mut bad = vec![];
    let mut stack = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { if p.file_name().is_some_and(|n| n != "bin") { stack.push(p) } continue } // src/bin: the grid spike, not the app
            if p.extension().is_none_or(|x| x != "rs") || p.file_name().is_some_and(|n| n == "theme.rs") { continue }
            for (i, line) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for n in named { if code.contains(&format!("Color32::{n}")) && !code.contains(&format!("Color32::{n}_")) { bad.push(format!("{}:{}: Color32::{n}", p.display(), i + 1)) } }
            }
        }
    }
    assert!(bad.is_empty(), "named egui colours outside theme.rs:\n{}", bad.join("\n"));
}
