use seltrans_core::config::{Config, Provider};
use serde_json::json;
fn provider(id: &str) -> Provider {
    serde_json::from_value(json!({"id":id,"name":id,"preset":"custom","kind":"openai","base_url":"https://example.invalid","api_key":"fixture","model":"a","models":["a","b","c"]})).unwrap()
}
#[test]
fn old_config_and_explicit_empty_do_not_alias() {
    let mut p = provider("1");
    assert_eq!(p.visible(), ["a", "b", "c"]);
    p.visible_models = Some(vec![]);
    assert!(p.visible().is_empty());
    assert!(p.validate_model().is_err());
    let again: Provider = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(again.visible().is_empty());
    assert_eq!(again.api_key, "fixture");
}
#[test]
fn reject_hidden_stale_cross_provider_and_extra_body_overrides() {
    let mut a = provider("1");
    a.visible_models = Some(vec!["a".into(), "manual".into()]);
    a.manual_models = vec!["manual".into()];
    let mut cfg = Config {
        providers: vec![a, provider("2")],
        active_provider: "1".into(),
        ..Default::default()
    };
    assert_eq!(cfg.providers[0].visible(), ["a", "manual"]);
    assert!(cfg.requested_provider("1", "a").is_ok());
    assert!(cfg.requested_provider("1", "b").is_err());
    assert!(cfg.requested_provider("2", "a").is_err());
    cfg.providers[0].extra_body = r#"{"model":"b"}"#.into();
    assert!(cfg.requested_provider("1", "a").is_err());
    cfg.providers[0].model = "b".into();
    assert!(cfg.requested_provider("1", "b").is_err());
    cfg.active_provider = "gone".into();
    assert!(cfg.active_provider().is_none());
}
