use csvedit_gui::dock::{Dock, DockTab};

#[test]
fn a_new_dock_holds_only_the_grid_and_the_grid_cannot_be_closed() {
    let mut d = Dock::new();
    assert_eq!(d.tabs(), vec![DockTab::Grid]);
    d.close(&DockTab::Grid);
    assert_eq!(d.tabs(), vec![DockTab::Grid]);
}
#[test]
fn open_places_bottom_or_right_never_twice_and_close_removes() {
    let mut d = Dock::new();
    d.open(DockTab::Errors);
    d.open(DockTab::Ai);
    d.open(DockTab::Panel("replace"));
    d.open(DockTab::Errors); // already there: no duplicate
    let mut t = d.tabs(); t.sort_by_key(|t| format!("{t:?}"));
    assert_eq!(t.len(), 4);
    assert!(d.contains(&DockTab::Errors) && d.contains(&DockTab::Panel("replace")));
    d.close(&DockTab::Errors);
    assert!(!d.contains(&DockTab::Errors) && d.contains(&DockTab::Ai));
}
#[test]
fn sync_follows_a_flag_in_both_directions_and_reports_a_user_close() {
    let mut d = Dock::new();
    assert!(d.sync(&DockTab::Sql, true));       // flag on: opened, flag stays on
    assert!(d.contains(&DockTab::Sql));
    assert!(!d.sync(&DockTab::Sql, false));     // flag off: closed
    assert!(!d.contains(&DockTab::Sql));
    d.open(DockTab::Sql);
    d.close(&DockTab::Sql);                      // the user closed the tab with its X
    assert!(!d.sync_back(&DockTab::Sql, true)); // the flag must follow: now false
    assert!(d.sync_back(&DockTab::Grid, true));  // grid always there
}

#[test]
fn the_docks_own_tab_bar_shows_only_when_something_besides_the_grid_is_docked() {
    let mut d = Dock::new();
    assert!(!d.shows_tab_bar(), "grid alone: the file name is in the app's tab row");
    d.open(DockTab::Sql);
    assert!(d.shows_tab_bar());
    d.close(&DockTab::Sql);
    assert!(!d.shows_tab_bar());
}
