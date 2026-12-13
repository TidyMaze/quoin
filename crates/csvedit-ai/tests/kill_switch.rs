use csvedit_ai::KillSwitch;

#[test]
fn global_kill_switch_is_shared_process_wide() {
    let a = KillSwitch::global();
    let b = KillSwitch::global();
    assert!(!a.is_engaged());
    a.engage();
    assert!(b.is_engaged());
    b.release();
    assert!(!a.is_engaged());
    assert!(!KillSwitch::new().is_engaged());
}
