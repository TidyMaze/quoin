use csvedit_ai::{KeyStore, MemoryKeyStore, ProviderKind, Secret};

#[test]
fn secret_debug_and_display_hide_the_value() {
    let s = Secret::new("sk-ant-SUPERSECRET");
    assert!(!format!("{s:?}").contains("SUPERSECRET"));
    assert_eq!(s.expose(), "sk-ant-SUPERSECRET");
}

#[test]
fn memory_store_roundtrip_and_delete() {
    let st = MemoryKeyStore::default();
    assert!(st.get(ProviderKind::Anthropic).unwrap().is_none());
    st.set(ProviderKind::Anthropic, Secret::new("k")).unwrap();
    assert_eq!(st.get(ProviderKind::Anthropic).unwrap().unwrap().expose(), "k");
    assert!(st.get(ProviderKind::OpenAi).unwrap().is_none());
    st.delete(ProviderKind::Anthropic).unwrap();
    assert!(st.get(ProviderKind::Anthropic).unwrap().is_none());
}

#[test]
fn hint_shows_only_the_last_four() {
    assert_eq!(Secret::new("sk-ant-abcdefghijklmnop-a4f2").hint(), "************a4f2");
    assert_eq!(Secret::new("short").hint(), "*****");
}
