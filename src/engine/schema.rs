//! Lightweight JSON Schema validation and JSON extraction for non-Claude
//! engines. Ensures every structured answer satisfies `plugin/schemas/*.json`
//! regardless of which CLI or API produced it (ADR 0078).

use serde_json::Value;

/// Extracts a JSON value from model output: tries raw JSON first, then a
/// fenced ```json ... ``` block, then the outermost `{ ... }` object.
pub fn extract_json(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && v.is_object()
    {
        return Some(v);
    }
    // Look for fenced ```json or ``` blocks.
    let mut rest = trimmed;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let body_start = after.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after[body_start..];
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if let Ok(v) = serde_json::from_str::<Value>(candidate)
                && v.is_object()
            {
                return Some(v);
            }
            rest = &body[end + 3..];
        } else {
            break;
        }
    }
    // Fall back to balanced brace scanning from the first '{'.
    let bytes = trimmed.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'{' {
            continue;
        }
        let mut depth = 0usize;
        let mut in_str = false;
        let mut esc = false;
        for (j, &c) in bytes[i..].iter().enumerate() {
            if in_str {
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    in_str = false;
                }
                continue;
            }
            match c {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let slice = &trimmed[i..=i + j];
                        if let Ok(v) = serde_json::from_str::<Value>(slice)
                            && v.is_object()
                        {
                            return Some(v);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Validates `value` against `schema`, returning a list of human-readable
/// violations (empty on success).
pub fn validate(schema: &Value, value: &Value) -> std::result::Result<(), Vec<String>> {
    let mut errors = Vec::new();
    check(schema, schema, value, "$", &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn resolve_ref<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
    if let Some(r) = node.get("$ref").and_then(Value::as_str)
        && let Some(ptr) = r.strip_prefix('#')
        && let Some(target) = root.pointer(ptr)
    {
        return resolve_ref(root, target);
    }
    node
}

fn check(root: &Value, node: &Value, val: &Value, path: &str, errs: &mut Vec<String>) {
    let s = resolve_ref(root, node);

    if let Some(any_of) = s.get("anyOf").and_then(Value::as_array) {
        let ok = any_of.iter().any(|sub| {
            let mut tmp = Vec::new();
            check(root, sub, val, path, &mut tmp);
            tmp.is_empty()
        });
        if !ok {
            errs.push(format!("{path}: does not match any allowed schema variant"));
        }
        return;
    }

    if let Some(one_of) = s.get("oneOf").and_then(Value::as_array) {
        let matches = one_of
            .iter()
            .filter(|sub| {
                let mut tmp = Vec::new();
                check(root, sub, val, path, &mut tmp);
                tmp.is_empty()
            })
            .count();
        if matches != 1 {
            errs.push(format!("{path}: must match exactly one schema variant"));
        }
        return;
    }

    if let Some(c) = s.get("const")
        && val != c
    {
        errs.push(format!("{path}: expected {c}"));
        return;
    }

    if let Some(allowed) = s.get("enum").and_then(Value::as_array)
        && !allowed.contains(val)
    {
        errs.push(format!("{path}: value {val} is not in enum"));
        return;
    }

    if let Some(ty) = s.get("type") {
        let type_ok = match ty {
            Value::String(t) => matches_type(t, val),
            Value::Array(ts) => ts
                .iter()
                .filter_map(Value::as_str)
                .any(|t| matches_type(t, val)),
            _ => true,
        };
        if !type_ok {
            errs.push(format!(
                "{path}: expected type {ty}, got {}",
                value_kind(val)
            ));
            return;
        }
    }

    match val {
        Value::Object(map) => {
            if let Some(req) = s.get("required").and_then(Value::as_array) {
                for k in req.iter().filter_map(Value::as_str) {
                    if !map.contains_key(k) {
                        errs.push(format!("{path}.{k}: missing required field"));
                    }
                }
            }
            let props = s.get("properties").and_then(Value::as_object);
            let addl = s.get("additionalProperties");
            for (k, v) in map {
                let child_path = format!("{path}.{k}");
                if let Some(prop_schema) = props.and_then(|p| p.get(k)) {
                    check(root, prop_schema, v, &child_path, errs);
                } else if let Some(addl_schema) = addl {
                    if addl_schema == &Value::Bool(false) {
                        errs.push(format!("{child_path}: unexpected property"));
                    } else if addl_schema.is_object() {
                        check(root, addl_schema, v, &child_path, errs);
                    }
                }
            }
        }
        Value::Array(items) => {
            if let Some(min) = s.get("minItems").and_then(Value::as_u64)
                && (items.len() as u64) < min
            {
                errs.push(format!("{path}: expected at least {min} items"));
            }
            if let Some(max) = s.get("maxItems").and_then(Value::as_u64)
                && (items.len() as u64) > max
            {
                errs.push(format!("{path}: expected at most {max} items"));
            }
            if let Some(item_schema) = s.get("items") {
                for (i, item) in items.iter().enumerate() {
                    check(root, item_schema, item, &format!("{path}[{i}]"), errs);
                }
            }
        }
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if let Some(min) = s.get("minimum").and_then(Value::as_f64)
                    && f < min
                {
                    errs.push(format!("{path}: {f} < minimum {min}"));
                }
                if let Some(max) = s.get("maximum").and_then(Value::as_f64)
                    && f > max
                {
                    errs.push(format!("{path}: {f} > maximum {max}"));
                }
            }
        }
        Value::String(st) => {
            if let Some(min) = s.get("minLength").and_then(Value::as_u64)
                && (st.chars().count() as u64) < min
            {
                errs.push(format!("{path}: string shorter than {min}"));
            }
        }
        _ => {}
    }
}

fn matches_type(t: &str, v: &Value) -> bool {
    match t {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        _ => true,
    }
}

fn value_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_raw_fenced_and_embedded_json() {
        assert_eq!(extract_json(r#"{"a":1}"#).unwrap()["a"], 1);
        let fenced = "Here is the verdict:\n```json\n{\"verdict\":\"approve\"}\n```\n";
        assert_eq!(extract_json(fenced).unwrap()["verdict"], "approve");
        let prose = "Done! Output: {\"ok\": true, \"nested\": {\"x\": 2}} thanks.";
        assert_eq!(extract_json(prose).unwrap()["nested"]["x"], 2);
        assert!(extract_json("no json here").is_none());
    }

    #[test]
    fn validates_verdict_schema() {
        let schema: Value =
            serde_json::from_str(crate::plugin::file("schemas/verdict.json")).unwrap();
        let bad = json!({"verdict": "maybe"});
        assert!(validate(&schema, &bad).is_err());

        let simple = json!({
            "type": "object",
            "required": ["verdict", "findings"],
            "additionalProperties": false,
            "properties": {
                "verdict": {"type": "string", "enum": ["approve", "changes"]},
                "findings": {"type": "array", "items": {"type": "string"}}
            }
        });
        assert!(validate(&simple, &json!({"verdict": "approve", "findings": []})).is_ok());
        assert!(
            validate(
                &simple,
                &json!({"verdict": "approve", "findings": [], "extra": 1})
            )
            .is_err()
        );
        assert!(validate(&simple, &json!({"verdict": "nope", "findings": []})).is_err());
    }
}
