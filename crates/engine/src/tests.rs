// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::json;

use super::*;

#[test]
fn rejects_unknown_command_or_bad_render_params() {
    let mut s = Session::new();
    assert!(matches!(
        s.execute("nope", &Value::Null),
        Err(EngineError::UnknownCommand(_))
    ));
    assert!(matches!(
        s.execute("view.render", &json!({ "format": "bmp" })),
        Err(EngineError::InvalidParams(_))
    ));
    assert!(matches!(
        s.execute("view.render", &json!({ "palette": "neon" })),
        Err(EngineError::InvalidParams(_))
    ));
    assert_eq!(
        parse_point_param(&json!({ "p": { "x": 10.0, "y": -20.0 } }), "p").ok(),
        Some(Point::new(10.0, -20.0))
    );
    assert!(parse_point_param(&json!({ "p": [1.0] }), "p").is_err());
}
