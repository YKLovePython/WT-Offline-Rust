use wt_jsonc::{parse_jsonc, parse_jsonc_as, strip_comments};

#[test]
fn strips_line_and_block_comments() {
    let input = r#"
{
  // a line comment
  "a": 1, /* inline */ "b": 2,
  "url": "http://example.com//not-a-comment",
  /*
     multi
     line
  */
  "c": "/* still a string */"
}
"#;
    let stripped = strip_comments(input);
    assert!(!stripped.contains("a line comment"));
    assert!(stripped.contains("http://example.com//not-a-comment"));
    assert!(stripped.contains("/* still a string */"));
    // Newlines inside block comments survive.
    assert_eq!(stripped.matches('\n').count(), input.matches('\n').count());

    let value = parse_jsonc(input).expect("parse");
    assert_eq!(value["a"], 1);
    assert_eq!(value["b"], 2);
    assert_eq!(value["c"], "/* still a string */");
}

#[derive(Debug, PartialEq, serde::Deserialize)]
struct Tuning {
    damage: f32,
    enabled: bool,
}

#[test]
fn typed_parse() {
    let tuning: Tuning = parse_jsonc_as(
        r#"{ "damage": 2.5, // comment
              "enabled": true }"#,
    )
    .expect("parse");
    assert_eq!(
        tuning,
        Tuning {
            damage: 2.5,
            enabled: true
        }
    );
}

#[test]
fn preserves_escaped_quotes() {
    let input = r#"{ "s": "a \" // b" }"#;
    let value = parse_jsonc(input).expect("parse");
    assert_eq!(value["s"], "a \" // b");
}
