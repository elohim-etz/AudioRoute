mod bridge;
mod config;
mod daemon;
mod policy;

use config::Config;
use serde_json::{json, Value};
use std::env;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    std::process::exit(dispatch(&args));
}

fn want_json(args: &[String]) -> bool {
    args.iter().any(|a| a == "--json")
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn onoff(v: Option<&String>) -> Result<bool, String> {
    match v.map(|s| s.as_str()) {
        Some("on") | Some("true") | Some("1") => Ok(true),
        Some("off") | Some("false") | Some("0") => Ok(false),
        _ => Err("expected on|off".into()),
    }
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string(v).unwrap_or_else(|_| "{}".into()));
}

fn status_json() -> Value {
    let snap = bridge::snapshot();
    let cfg = Config::load();
    let (running, pid) = daemon::status();
    json!({
        "version": VERSION,
        "daemon": {"running": running, "pid": pid},
        "config": cfg,
        "live": {
            "phone_state": snap.phone_state,
            "forces": snap.forces,
            "outputs": snap.outputs,
            "inputs": snap.inputs,
        }
    })
}

fn dispatch(args: &[String]) -> i32 {
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    match cmd {
        "status" => {
            let v = status_json();
            if want_json(args) {
                print_json(&v);
            } else {
                let cfg = Config::load();
                let (running, pid) = daemon::status();
                println!("AudioRoute v{VERSION}");
                println!("  enabled : {}", if cfg.enabled { "on" } else { "off" });
                println!("  input   : {}  (block accessory mic: {})", cfg.input.mode, cfg.guards.block_accessory_mic);
                println!("  output  : {}  (block accessory out: {})", cfg.output.mode, cfg.guards.block_accessory_output);
                println!("  daemon  : {} (pid {pid})", if running { "running" } else { "stopped" });
                println!("  state   : {}", v["live"]["phone_state"].as_str().unwrap_or("?"));
                println!("  outputs : {}", v["live"]["outputs"].as_array().map(|a| a.iter().filter_map(|d| d["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default());
                println!("  inputs  : {}", v["live"]["inputs"].as_array().map(|a| a.iter().filter_map(|d| d["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default());
            }
            0
        }
        "get" => {
            let cfg = Config::load();
            let key = args.get(1).map(|s| s.as_str()).unwrap_or("");
            let out = match key {
                "enabled" => if cfg.enabled { "on" } else { "off" }.to_string(),
                "input" => cfg.input.mode.clone(),
                "output" => cfg.output.mode.clone(),
                "block-mic" => if cfg.guards.block_accessory_mic { "on" } else { "off" }.to_string(),
                "block-output" => if cfg.guards.block_accessory_output { "on" } else { "off" }.to_string(),
                "calls" => if cfg.output.include_calls { "on" } else { "off" }.to_string(),
                "poll" => cfg.advanced.poll_ms.to_string(),
                _ => { eprintln!("unknown key"); return 1; }
            };
            println!("{out}");
            0
        }
        "set" => {
            let key = args.get(1).map(|s| s.as_str()).unwrap_or("");
            let val = args.get(2).cloned();
            let mut cfg = Config::load();
            let res: Result<(), String> = (|| {
                match key {
                    "enabled" => cfg.enabled = onoff(val.as_ref())?,
                    "block-mic" => cfg.guards.block_accessory_mic = onoff(val.as_ref())?,
                    "block-output" => cfg.guards.block_accessory_output = onoff(val.as_ref())?,
                    "calls" => cfg.output.include_calls = onoff(val.as_ref())?,
                    "input" => {
                        let v = val.ok_or("missing mode")?;
                        if !config::INPUT_MODES.contains(&v.as_str()) { return Err(format!("invalid input mode: {v}")); }
                        cfg.input.mode = v;
                        cfg.input.address = flag(args, "--address").unwrap_or_default();
                    }
                    "output" => {
                        let v = val.ok_or("missing mode")?;
                        if !config::OUTPUT_MODES.contains(&v.as_str()) { return Err(format!("invalid output mode: {v}")); }
                        cfg.output.mode = v;
                        cfg.output.address = flag(args, "--address").unwrap_or_default();
                    }
                    "poll" => {
                        cfg.advanced.poll_ms = val.and_then(|v| v.parse::<u64>().ok()).ok_or("missing ms")?.clamp(500, 60000);
                    }
                    _ => return Err(format!("unknown key: {key}")),
                }
                Ok(())
            })();
            if let Err(e) = res { eprintln!("{e}"); return 1; }
            if let Err(e) = cfg.save() { eprintln!("{e}"); return 1; }
            let report = policy::apply_now(&cfg);
            if want_json(args) { print_json(&report); } else { print_json(&report); }
            if report["ok"] == json!(true) { 0 } else { 2 }
        }
        "force" => {
            let u: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(-1);
            let c: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(-1);
            if !(0..=4).contains(&u) || !(0..=15).contains(&c) {
                eprintln!("usage: audioroute force <usage 0-4> <config 0-15>");
                return 1;
            }
            let mut cfg = Config::load();
            if c == 0 { cfg.advanced.forces.remove(&u.to_string()); }
            else { cfg.advanced.forces.insert(u.to_string(), c); }
            if let Err(e) = cfg.save() { eprintln!("{e}"); return 1; }
            print_json(&policy::apply_now(&cfg));
            0
        }
        "apply" => { print_json(&policy::apply_now(&Config::load())); 0 }
        "reset" => { print_json(&policy::reset_all()); 0 }
        "devices" => match bridge::call(&["devices"]) {
            Ok(v) => { print_json(&v); 0 }
            Err(e) => { eprintln!("{e}"); 1 }
        },
        "presets" => match bridge::call(&["presets"]) {
            Ok(v) => { print_json(&v); 0 }
            Err(e) => { eprintln!("{e}"); 1 }
        },
        "log" => {
            let n: usize = flag(args, "--tail").and_then(|s| s.parse().ok()).unwrap_or(60);
            let body = std::fs::read_to_string(config::log_path()).unwrap_or_default();
            let lines: Vec<&str> = body.lines().collect();
            for l in lines.iter().skip(lines.len().saturating_sub(n)) { println!("{l}"); }
            0
        }
        "start" => match daemon::start() { Ok(_) => { println!("daemon started"); 0 } Err(e) => { eprintln!("{e}"); 1 } },
        "stop" => { daemon::stop(); println!("daemon stopped"); 0 }
        "restart" => { daemon::stop(); std::thread::sleep(std::time::Duration::from_millis(300));
            match daemon::start() { Ok(_) => { println!("daemon restarted"); 0 } Err(e) => { eprintln!("{e}"); 1 } } }
        "daemon" => { daemon::run(args.iter().any(|a| a == "--once")); 0 }
        "version" | "--version" | "-v" => { println!("audioroute {VERSION}"); 0 }
        _ => { help(); if cmd == "help" || cmd == "--help" || cmd == "-h" { 0 } else { 1 } }
    }
}

fn help() {
    println!(
"AudioRoute v{VERSION} — universal audio source switcher (root)

USAGE:
  audioroute status [--json]          live status (fast, no JVM)
  audioroute devices | presets        detailed device / routing dump (bridge)
  audioroute get <key>                enabled|input|output|block-mic|block-output|calls|poll
  audioroute set enabled <on|off>
  audioroute set input  <auto|internal|wired|bt|usb> [--address ADDR]
  audioroute set output <auto|speaker|earpiece|wired|bt|usb> [--address ADDR]
  audioroute set block-mic <on|off>       never use accessory microphones
  audioroute set block-output <on|off>    never auto-switch to accessory outputs
  audioroute set calls <on|off>           also route phone-call strategy
  audioroute set poll <ms>                watcher interval (500-60000)
  audioroute force <usage 0-4> <cfg 0-15> advanced setForceUse override
  audioroute apply | reset            re-assert / clear everything
  audioroute start | stop | restart   guard daemon control
  audioroute daemon [--once]          run watcher in foreground
  audioroute log [--tail N]           show daemon log"
    );
}
