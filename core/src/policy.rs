use crate::bridge::{self, Dev, Snapshot};
use crate::config::{Config, State};
use serde_json::{json, Value};

fn priorities(mode: &str, input: bool) -> &'static [i32] {
    if input {
        match mode {
            "internal" => &[15],
            "wired" => &[3],
            "bt" => &[7, 26],
            "usb" => &[22, 11],
            _ => &[],
        }
    } else {
        match mode {
            "speaker" => &[2, 24],
            "earpiece" => &[1],
            "wired" => &[3, 4],
            "bt" => &[8, 7, 27],
            "usb" => &[22, 11],
            _ => &[],
        }
    }
}

fn pick<'a>(devs: &'a [Dev], mode: &str, address: &str, input: bool) -> Option<&'a Dev> {
    let prio = priorities(mode, input);
    if !address.is_empty() {
        if let Some(d) = devs.iter().find(|d| prio.contains(&d.dev_type) && d.address == address) {
            return Some(d);
        }
    }
    for t in prio {
        if let Some(d) = devs.iter().find(|d| d.dev_type == *t) {
            return Some(d);
        }
    }
    None
}

fn accessories(devs: &[Dev], input: bool) -> Vec<Dev> {
    let types: &[i32] = if input { &[3, 7, 22, 11, 26] } else { &[3, 4, 7, 8, 22, 11, 26, 27] };
    devs.iter().filter(|d| types.contains(&d.dev_type)).cloned().collect()
}

fn blocks_csv(blocks: &[Dev]) -> String {
    if blocks.is_empty() {
        "-".into()
    } else {
        blocks.iter().map(|d| format!("{}|{}", d.dev_type, d.address)).collect::<Vec<_>>().join(",")
    }
}

fn stored_csv(stored: &[String]) -> String {
    if stored.is_empty() { "-".into() } else { stored.join(",") }
}

fn fallback_force(mode: &str) -> i32 {
    match mode {
        "speaker" => 1,  // FORCE_SPEAKER
        "wired" => 2,    // FORCE_HEADPHONES
        "bt" => 4,       // FORCE_BT_A2DP
        _ => 0,          // FORCE_NONE
    }
}

fn merge(steps: &mut Vec<String>, ok: &mut bool, label: &str, r: Result<Value, String>) {
    match r {
        Ok(v) => {
            if v.get("ok").and_then(|o| o.as_bool()) == Some(false) {
                *ok = false;
                if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
                    steps.push(format!("[{label}] error: {e}"));
                }
            }
            if let Some(arr) = v.get("steps").and_then(|s| s.as_array()) {
                for s in arr {
                    if let Some(s) = s.as_str() {
                        steps.push(format!("[{label}] {s}"));
                    }
                }
            }
        }
        Err(e) => {
            *ok = false;
            steps.push(format!("[{label}] {e}"));
        }
    }
}

/// Idempotent apply: safe to call from CLI, WebUI and daemon alike.
pub fn apply(cfg: &Config, st: &mut State) -> Value {
    let snap: Snapshot = bridge::snapshot();
    if snap.outputs.is_empty() && snap.inputs.is_empty() {
        return json!({"ok": false, "error": "audioserver not ready (empty policy dump)"});
    }
    let mut steps: Vec<String> = Vec::new();
    let mut waiting: Vec<String> = Vec::new();
    let mut ok = true;

    // ---- INPUT ----
    let want_in = cfg.enabled && (cfg.input.mode != "auto" || cfg.guards.block_accessory_mic);
    if want_in {
        let target = if cfg.input.mode != "auto" {
            pick(&snap.inputs, &cfg.input.mode, &cfg.input.address, true)
        } else { None };
        if cfg.input.mode != "auto" && target.is_none() {
            waiting.push(format!("input:{}", cfg.input.mode));
        }
        let mut blocks = if cfg.guards.block_accessory_mic { accessories(&snap.inputs, true) } else { Vec::new() };
        if let Some(t) = target {
            blocks.retain(|d| !(d.dev_type == t.dev_type && d.address == t.address));
        }
        let (ty, addr) = target.map(|d| (d.dev_type, d.address.clone())).unwrap_or((0, String::new()));
        let csv = blocks_csv(&blocks);
        merge(&mut steps, &mut ok, "input",
            bridge::call(&["input", &ty.to_string(), &addr, &csv]));
        st.input_applied = true;
        st.last_input_blocks = blocks.iter().map(|d| format!("{}|{}", d.dev_type, d.address)).collect();
    } else if st.input_applied {
        merge(&mut steps, &mut ok, "input-reset",
            bridge::call(&["input-reset", &stored_csv(&st.last_input_blocks)]));
        st.input_applied = false;
        st.last_input_blocks.clear();
    }

    // ---- OUTPUT ----
    let want_out = cfg.enabled && (cfg.output.mode != "auto" || cfg.guards.block_accessory_output);
    if want_out {
        let target = if cfg.output.mode != "auto" {
            pick(&snap.outputs, &cfg.output.mode, &cfg.output.address, false)
        } else { None };
        if cfg.output.mode != "auto" && target.is_none() {
            waiting.push(format!("output:{}", cfg.output.mode));
        }
        let mut blocks = if cfg.guards.block_accessory_output { accessories(&snap.outputs, false) } else { Vec::new() };
        if let Some(t) = target {
            blocks.retain(|d| !(d.dev_type == t.dev_type && d.address == t.address));
        }
        let (ty, addr) = target.map(|d| (d.dev_type, d.address.clone())).unwrap_or((0, String::new()));
        let csv = blocks_csv(&blocks);
        let fb = fallback_force(&cfg.output.mode).to_string();
        let calls = if cfg.output.include_calls { "1" } else { "0" };
        merge(&mut steps, &mut ok, "output",
            bridge::call(&["output", &ty.to_string(), &addr, calls, &csv, &fb]));
        st.output_applied = true;
        st.last_output_blocks = blocks.iter().map(|d| format!("{}|{}", d.dev_type, d.address)).collect();
    } else if st.output_applied {
        merge(&mut steps, &mut ok, "output-reset",
            bridge::call(&["output-reset", &stored_csv(&st.last_output_blocks)]));
        st.output_applied = false;
        st.last_output_blocks.clear();
    }

    // ---- ADVANCED FORCE-USE MATRIX ----
    let mut any_force = false;
    for (k, v) in &cfg.advanced.forces {
        if let Ok(u) = k.parse::<usize>() {
            if u <= 4 {
                any_force = true;
                if snap.forces.get(bridge::usage_name(u)).copied() != Some(*v) {
                    merge(&mut steps, &mut ok, "force",
                        bridge::call(&["force", k, &v.to_string()]));
                }
            }
        }
    }
    if !any_force && st.forces_applied {
        for u in [0usize, 1, 2, 4] {
            if snap.forces.get(bridge::usage_name(u)).copied().unwrap_or(0) != 0 {
                merge(&mut steps, &mut ok, "force-reset",
                    bridge::call(&["force", &u.to_string(), "0"]));
            }
        }
    }
    st.forces_applied = any_force;

    let _ = st.save();
    json!({"ok": ok, "steps": steps, "waiting": waiting})
}

pub fn apply_now(cfg: &Config) -> Value {
    let mut st = State::load();
    apply(cfg, &mut st)
}

pub fn reset_all() -> Value {
    let cfg = Config::default();
    let _ = cfg.save();
    let st = State::load();
    let mut steps: Vec<String> = Vec::new();
    let mut ok = true;
    merge(&mut steps, &mut ok, "input-reset",
        bridge::call(&["input-reset", &stored_csv(&st.last_input_blocks)]));
    merge(&mut steps, &mut ok, "output-reset",
        bridge::call(&["output-reset", &stored_csv(&st.last_output_blocks)]));
    for u in [0usize, 1, 2, 4] {
        merge(&mut steps, &mut ok, "force-reset",
            bridge::call(&["force", &u.to_string(), "0"]));
    }
    let _ = State::default().save();
    json!({"ok": ok, "steps": steps})
}
