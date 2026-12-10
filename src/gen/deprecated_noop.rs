use crate::ir::{ApiSpec, RustType};
use crate::spec::OpenApiSpec;

const FIXTURE: &str = include_str!("fixtures/deprecated_noop.yaml");

fn fixture() -> ApiSpec {
    let spec: OpenApiSpec = serde_yaml_ng::from_str(FIXTURE).unwrap();
    ApiSpec::from_openapi(&spec)
}

fn section<'a>(code: &'a str, start: &str, end: &str) -> &'a str {
    let from = code
        .find(start)
        .unwrap_or_else(|| panic!("missing {start:?} in:\n{code}"));
    let rest = &code[from..];
    let to = rest.find(end).map_or(rest.len(), |i| i + end.len());
    &rest[..to]
}

#[test]
fn a_noop_body_field_stays_optional_in_the_ir() {
    let api = fixture();
    let op = api.operations.iter().find(|o| o.id == "get_widget").unwrap();
    let field = op
        .request_body
        .as_ref()
        .unwrap()
        .fields
        .iter()
        .find(|f| f.name == "legacy-mode")
        .unwrap();
    assert!(field.noop.is_some());
    assert!(!field.required);
    assert_eq!(field.rust_type, RustType::Option(Box::new(RustType::String)));
}

#[test]
fn a_noop_body_field_stays_in_the_tool_input_marked_deprecated() {
    let code = super::mcp::generate(&fixture());
    let input = section(&code, "struct GetWidgetInput {", "}");
    assert!(
        input.contains(
            "#[schemars(description = \"Deprecated, has no effect: removed in 5.0.43 (since 2026-12-10). the API ignores the mode. The old rendering mode\")]\n    legacy_mode: Option<String>,"
        ),
        "{input}"
    );
}

#[test]
fn a_noop_body_field_is_never_forwarded() {
    let code = super::mcp::generate(&fixture());
    let tool = section(&code, "async fn get_widget(", "\n    }\n");
    assert!(tool.contains("legacy_mode: None,"), "{tool}");
    assert!(!tool.contains("input.legacy_mode.clone()"), "{tool}");
    assert!(tool.contains("name: input.name.clone(),"), "{tool}");
}

#[test]
fn a_noop_body_field_warns_in_the_tool_result() {
    let code = super::mcp::generate(&fixture());
    let tool = section(&code, "async fn get_widget(", "\n    }\n");
    assert!(tool.contains("let mut answer = match self.client.get_widget(&req).await {"), "{tool}");
    assert!(
        tool.contains(
            "if input.legacy_mode.is_some() {\n            answer = format!(\"{answer}\\nwarning: legacy_mode is deprecated, has no effect: removed in 5.0.43 (since 2026-12-10). the API ignores the mode\");"
        ),
        "{tool}"
    );
    assert!(tool.trim_end().ends_with("answer\n    }"), "{tool}");
}

#[test]
fn a_noop_query_parameter_is_accepted_but_not_sent() {
    let api = fixture();
    let mcp = super::mcp::generate(&api);
    let input = section(&mcp, "struct ListWidgetsInput {", "}");
    assert!(input.contains("legacy_filter: Option<String>,"), "{input}");
    let tool = section(&mcp, "async fn list_widgets(", "\n    }\n");
    assert!(tool.contains("self.client.list_widgets(input.limit"), "{tool}");
    assert!(!tool.contains("input.legacy_filter.as_deref()"), "{tool}");
    assert!(tool.contains("if input.legacy_filter.is_some() {"), "{tool}");

    let client = super::client::generate(&api);
    let method = section(&client, "pub async fn list_widgets(", "\n    }\n");
    assert!(!method.contains("legacy_filter"), "{method}");
    assert!(!method.contains("legacy-filter"), "{method}");
}

#[test]
fn a_noop_response_field_stays_in_the_type_and_is_never_populated() {
    let code = super::types::generate(&fixture());
    let output = section(&code, "pub struct GetWidgetOutput {", "}");
    assert!(
        output.contains(
            "    /// Deprecated, has no effect: removed in 5.0.43 (since 2026-12-10). no longer returned\n    #[serde(skip)]\n"
        ),
        "{output}"
    );
    assert!(output.contains("pub legacy_score: Option<i64>,"), "{output}");
}

#[test]
fn a_removed_enum_value_stays_accepted() {
    let code = super::types::generate(&fixture());
    let mode = section(&code, "pub enum WidgetMode {", "}");
    assert!(mode.contains("Fast,"), "{mode}");
    assert!(mode.contains("Classic,"), "{mode}");
}

