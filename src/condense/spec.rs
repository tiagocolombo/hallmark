//! Filter for TLA+ model checkers (`hall spec`, `everystate`, `tlx`, `tlc`).
//! Keeps violated invariants/properties, dead actions, minimal state diffs,
//! and trace conformance mismatches; drops passing checks and raw state dumps.

use serde_json::Value;

use super::{Filter, Limits, capped, is_program, subcommand, words};

pub struct Spec;

impl Filter for Spec {
    fn name(&self) -> &'static str {
        "spec"
    }

    fn applies(&self, cmd: &[String]) -> bool {
        let w = words(cmd);
        let is_hall_spec = subcommand(&w, "hall") == Some("spec");
        let is_checker = w.iter().any(|tok| {
            is_program(tok, "everystate") || is_program(tok, "tlx") || is_program(tok, "tlc")
        });
        is_hall_spec || is_checker
    }

    fn keep(&self, lines: &[&str], _limits: &Limits) -> Option<Vec<String>> {
        // First try structured JSON from `hall spec` or `everystate -json`.
        if let Some(json_lines) = keep_json(lines) {
            return Some(json_lines);
        }
        // Fallback for text output from `hall spec` or TLC-compatible tools.
        let mut out = Vec::new();
        for &l in lines {
            let t = l.trim();
            if t.starts_with('✗')
                || t.starts_with("violated:")
                || t.starts_with("dead actions:")
                || t.starts_with("unmapped ")
                || t.starts_with("Error:")
                || t.contains("Invariant ")
                || t.contains("Temporal properties were violated")
                || t.contains("Deadlock reached")
                || t.starts_with("State ")
                || t.starts_with("line ")
            {
                out.push(l.to_string());
            }
        }
        if out.is_empty() {
            return None;
        }
        Some(capped(&out, 80))
    }
}

fn keep_json(lines: &[&str]) -> Option<Vec<String>> {
    let v = lines
        .iter()
        .rev()
        .map(|l| l.trim())
        .filter(|l| l.starts_with('{'))
        .find_map(|l| serde_json::from_str::<Value>(l).ok())?;

    let mut out = Vec::new();
    // `hall spec check --json`
    if let Some(checks) = v.get("checks").and_then(Value::as_array) {
        for c in checks {
            if c.get("passed").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let name = c.get("name").and_then(Value::as_str).unwrap_or("spec");
            let status = c.get("status").and_then(Value::as_str).unwrap_or("failed");
            let mut head = format!("FAIL spec {name} ({status})");
            if let Some(violated) = c.get("violated").and_then(Value::as_str) {
                head.push_str(&format!(": {violated}"));
            }
            out.push(head);
            if let Some(msg) = c.get("message").and_then(Value::as_str) {
                out.push(format!("  {msg}"));
            }
            if let Some(dead) = c.get("dead_actions").and_then(Value::as_array)
                && !dead.is_empty()
            {
                let names: Vec<&str> = dead.iter().filter_map(Value::as_str).collect();
                out.push(format!("  dead actions: {}", names.join(", ")));
            }
            if let Some(trace) = c.get("trace").and_then(Value::as_array) {
                for step in trace.iter().take(25) {
                    let n = step.get("step").and_then(Value::as_u64).unwrap_or(0);
                    let act = step.get("action").and_then(Value::as_str).unwrap_or("Init");
                    let changes: Vec<String> = step
                        .get("changes")
                        .and_then(Value::as_object)
                        .map(|m| {
                            m.iter()
                                .map(|(k, val)| {
                                    let s = val.to_string();
                                    format!("{k}={}", crate::output::clip(&s, 160))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(format!("  {n}. {act}: {}", changes.join(", ")));
                }
            }
        }
        if let Some(muts) = v.get("mutations").and_then(Value::as_array) {
            for m in muts {
                if m.get("passed").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let name = m.get("name").and_then(Value::as_str).unwrap_or("mutation");
                let msg = m
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("vacuous mutation");
                out.push(format!("FAIL mutation {name}: {msg}"));
            }
        }
        if let Some(traces) = v.get("traces").and_then(Value::as_array) {
            for t in traces {
                if t.get("passed").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let path = t.get("trace").and_then(Value::as_str).unwrap_or("trace");
                let line = t
                    .get("line")
                    .and_then(Value::as_u64)
                    .map(|l| format!(" line {l}"))
                    .unwrap_or_default();
                let msg = t
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("mismatch");
                out.push(format!("FAIL trace {path}{line}: {msg}"));
            }
        }
        if let Some(inv) = v.get("invariants")
            && inv.get("passed").and_then(Value::as_bool) == Some(false)
        {
            push_invariant_audit_failures(inv, &mut out);
        }
        return (!out.is_empty()).then(|| capped(&out, 80));
    }

    // `hall spec audit --json`
    if v.get("mappings").and_then(Value::as_array).is_some()
        && v.get("passed").and_then(Value::as_bool) == Some(false)
    {
        push_invariant_audit_failures(&v, &mut out);
        return (!out.is_empty()).then(|| capped(&out, 80));
    }

    // `hall spec conform --json` (trace path is a string, not an array)
    if let Some(trace_path) = v.get("trace").and_then(Value::as_str)
        && v.get("passed").and_then(Value::as_bool) == Some(false)
    {
        let status = v
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("mismatch");
        let line = v
            .get("line")
            .and_then(Value::as_u64)
            .map(|l| format!(" line {l}"))
            .unwrap_or_default();
        out.push(format!("FAIL conform {trace_path}{line} ({status})"));
        if let Some(msg) = v.get("message").and_then(Value::as_str) {
            out.push(format!("  {msg}"));
        }
        if let Some(nearest) = v.get("nearest").and_then(Value::as_array) {
            for cand in nearest.iter().take(5) {
                if let Some(act) = cand.get("action").and_then(Value::as_str) {
                    let diffs: Vec<String> = cand
                        .get("differs")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|d| {
                                    let var = d.get("var")?.as_str()?;
                                    let obs = d.get("observed")?;
                                    let exp = d.get("expected")?;
                                    Some(format!("{var}: got {obs}, expected {exp}"))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(format!("  nearest {act}: {}", diffs.join("; ")));
                }
            }
        }
        return Some(capped(&out, 80));
    }

    // `hall spec verify-neg --json` (vacuous mutation has passed=false, status="ok")
    if v.get("passed").and_then(Value::as_bool) == Some(false) && v.get("cfg").is_some() {
        let name = v.get("name").and_then(Value::as_str).unwrap_or("mutation");
        let status = v.get("status").and_then(Value::as_str).unwrap_or("failed");
        out.push(format!("FAIL verify-neg {name} ({status})"));
        if let Some(msg) = v.get("message").and_then(Value::as_str) {
            out.push(format!("  {msg}"));
        }
        return Some(capped(&out, 80));
    }

    // Raw `everystate -json`
    if let Some(status) = v.get("status").and_then(Value::as_str)
        && status != "ok"
        && status != "conforms"
    {
        let mut head = format!("FAIL ({status})");
        if let Some(name) = v.get("name").and_then(Value::as_str) {
            head.push_str(&format!(": {name}"));
        }
        out.push(head);
        if let Some(msg) = v.get("message").and_then(Value::as_str) {
            out.push(format!("  {msg}"));
        }
        for step in crate::spec::condense_trace(&v).into_iter().take(25) {
            let act = step.action.as_deref().unwrap_or("Init");
            let vars: Vec<String> = step
                .changes
                .iter()
                .map(|(k, val)| format!("{k}={val}"))
                .collect();
            out.push(format!("  {}. {act}: {}", step.step, vars.join(", ")));
        }
        return Some(capped(&out, 80));
    }

    None
}

fn push_invariant_audit_failures(v: &Value, out: &mut Vec<String>) {
    let mapped = v.get("mapped").and_then(Value::as_u64).unwrap_or(0);
    let total = v.get("total").and_then(Value::as_u64).unwrap_or(0);
    let unmapped = v.get("unmapped").and_then(Value::as_u64).unwrap_or(0);
    out.push(format!(
        "FAIL invariant audit: {mapped}/{total} mapped ({unmapped} unmapped)"
    ));
    if let Some(mappings) = v.get("mappings").and_then(Value::as_array) {
        for m in mappings {
            if m.get("mapped").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let spec = m.get("spec").and_then(Value::as_str).unwrap_or("spec");
            let name = m.get("name").and_then(Value::as_str).unwrap_or("invariant");
            let kind = m.get("kind").and_then(Value::as_str).unwrap_or("invariant");
            out.push(format!("  unmapped {kind}: {spec}::{name}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::condense::condense;

    #[test]
    fn condenses_hall_spec_check_failure_json() {
        let padding = "x".repeat(2500);
        let raw = format!(
            "{{\"passed\":false,\"runner\":\"builtin\",\"checks\":[{{\"name\":\"HallmarkLoop\",\"tla\":\"specs/HallmarkLoop.tla\",\"cfg\":\"specs/HallmarkLoop.cfg\",\"passed\":false,\"status\":\"invariant\",\"violated\":\"HallmarkMatchesHead\",\"generated\":222,\"distinct\":123,\"depth\":7,\"trace\":[{{\"step\":1,\"action\":null,\"changes\":{{\"state\":\"Development\",\"pad\":\"{padding}\"}}}},{{\"step\":2,\"action\":\"PullBack\",\"changes\":{{\"sha\":\"2\"}}}}],\"duration_ms\":10}}],\"mutations\":[{{\"name\":\"HallmarkLoop.neg\",\"tla\":\"specs/HallmarkLoop.tla\",\"cfg\":\"specs/HallmarkLoop.neg.cfg\",\"passed\":false,\"status\":\"ok\",\"message\":\"vacuous spec\",\"duration_ms\":5}}],\"traces\":[{{\"tla\":\"specs/HallmarkLoop.tla\",\"cfg\":\"specs/HallmarkLoop.cfg\",\"trace\":\"specs/traces/HallmarkLoop.jsonl\",\"passed\":false,\"status\":\"mismatch\",\"observations\":3,\"matched\":2,\"candidates\":1,\"line\":3,\"message\":\"bad step\",\"duration_ms\":2}}],\"next\":[]}}\n"
        );
        let c = condense(&["hall spec check".into()], &raw, 6, &Limits::default());
        assert!(
            c.text
                .contains("FAIL spec HallmarkLoop (invariant): HallmarkMatchesHead")
        );
        assert!(c.text.contains("2. PullBack: sha=\"2\""));
        assert!(
            c.text
                .contains("FAIL mutation HallmarkLoop.neg: vacuous spec")
        );
        assert!(
            c.text
                .contains("FAIL trace specs/traces/HallmarkLoop.jsonl line 3: bad step")
        );
    }

    #[test]
    fn condenses_conform_and_verify_neg_and_text_fallback() {
        let padding = "p".repeat(2500);
        let conform_raw = format!(
            "{{\"tla\":\"specs/A.tla\",\"cfg\":\"specs/A.cfg\",\"trace\":\"run.jsonl\",\"passed\":false,\"status\":\"mismatch\",\"observations\":3,\"matched\":2,\"candidates\":1,\"line\":3,\"message\":\"FinishShip cannot happen\",\"nearest\":[{{\"action\":\"PullBack\",\"differs\":[{{\"var\":\"state\",\"observed\":\"Closed\",\"expected\":\"Development\"}}]}}],\"extra\":\"{padding}\",\"duration_ms\":4,\"next\":[]}}\n"
        );
        let c = condense(
            &["hall spec conform specs/A.tla --trace run.jsonl".into()],
            &conform_raw,
            6,
            &Limits::default(),
        );
        assert!(c.text.contains("FAIL conform run.jsonl line 3 (mismatch)"));
        assert!(c.text.contains("FinishShip cannot happen"));
        assert!(
            c.text
                .contains("nearest PullBack: state: got \"Closed\", expected \"Development\"")
        );

        let neg_raw = format!(
            "{{\"name\":\"A.neg\",\"tla\":\"specs/A.tla\",\"cfg\":\"specs/A.neg.cfg\",\"passed\":false,\"status\":\"ok\",\"message\":\"vacuous spec {padding}\",\"duration_ms\":3,\"next\":[]}}\n"
        );
        let c = condense(
            &["hall spec verify-neg specs/A.tla --config specs/A.neg.cfg".into()],
            &neg_raw,
            6,
            &Limits::default(),
        );
        assert!(c.text.contains("FAIL verify-neg A.neg (ok)"));
        assert!(c.text.contains("vacuous spec"));

        assert!(Spec.applies(&["everystate Spec.tla".into()]));
        assert!(Spec.applies(&["tlx check Spec.tla".into()]));
        assert!(Spec.applies(&["tlc Spec.tla".into()]));
        let tlc_text = format!(
            "{}\nError: Invariant NoDoubleShip is violated.\nState 1: <Initial predicate>\n",
            "Progress(10) at 2026-01-01: 1000 states generated.\n".repeat(80)
        );
        let c = condense(&["tlc Spec.tla".into()], &tlc_text, 12, &Limits::default());
        assert!(
            c.text
                .contains("Error: Invariant NoDoubleShip is violated.")
        );
        assert!(c.text.contains("State 1:"));
        assert!(!c.text.contains("Progress(10)"));
    }

    #[test]
    fn condenses_invariant_audit_failures_in_check_audit_and_text() {
        let padding = "x".repeat(2500);
        let check_raw = format!(
            "{{\"passed\":false,\"runner\":\"builtin\",\"checks\":[{{\"name\":\"Pay\",\"tla\":\"specs/Pay.tla\",\"cfg\":\"specs/Pay.cfg\",\"passed\":true,\"status\":\"ok\",\"generated\":50,\"distinct\":20,\"depth\":5,\"duration_ms\":4,\"pad\":\"{padding}\"}}],\"invariants\":{{\"passed\":false,\"total\":2,\"mapped\":1,\"unmapped\":1,\"mappings\":[{{\"spec\":\"Pay\",\"name\":\"ValidAmount\",\"kind\":\"invariant\",\"mapped\":true,\"references\":[\"tests/pay.rs:1\"]}},{{\"spec\":\"Pay\",\"name\":\"NoDoubleCharge\",\"kind\":\"invariant\",\"mapped\":false}}]}},\"next\":[]}}\n"
        );
        let c = condense(
            &["hall spec check".into()],
            &check_raw,
            6,
            &Limits::default(),
        );
        assert!(
            c.text
                .contains("FAIL invariant audit: 1/2 mapped (1 unmapped)"),
            "{}",
            c.text
        );
        assert!(
            c.text.contains("unmapped invariant: Pay::NoDoubleCharge"),
            "{}",
            c.text
        );
        assert!(!c.text.contains("ValidAmount"), "{}", c.text);

        let audit_raw = format!(
            "{{\"dir\":\"specs\",\"passed\":false,\"total\":1,\"mapped\":0,\"unmapped\":1,\"mappings\":[{{\"spec\":\"Pay\",\"name\":\"NoDoubleCharge\",\"kind\":\"invariant\",\"mapped\":false,\"pad\":\"{padding}\"}}],\"next\":[]}}\n"
        );
        let c = condense(
            &["hall spec audit".into()],
            &audit_raw,
            6,
            &Limits::default(),
        );
        assert!(
            c.text.contains("unmapped invariant: Pay::NoDoubleCharge"),
            "{}",
            c.text
        );

        let text_raw = format!(
            "{}✗ invariant audit · 0/1 mapped\n  unmapped invariant: Pay::NoDoubleCharge\n",
            "✓ ok · 10 states\n".repeat(150)
        );
        let c = condense(
            &["hall spec check".into()],
            &text_raw,
            6,
            &Limits::default(),
        );
        assert!(
            c.text.contains("unmapped invariant: Pay::NoDoubleCharge"),
            "{}",
            c.text
        );
    }
}
