use serde::Serialize;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Module dir: env override, else derive from <moddir>/bin/audioroute.
pub fn moddir() -> PathBuf {
    if let Ok(p) = std::env::var("AUDIOROUTE_MODDIR") {
        return PathBuf::from(p);
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().and_then(|b| b.parent()).map(|m| m.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("/data/adb/modules/audio_route"))
}

/// Run a command with a hard timeout; drains pipes on threads (no deadlock).
pub fn run(bin: &str, args: &[&str], timeout_ms: u64) -> Result<(i32, String, String), String> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {bin}: {e}"))?;

    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let t2 = thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                if start.elapsed().as_millis() > timeout_ms as u128 {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("wait {bin}: {e}")),
        }
    };
    let stdout = t1.join().unwrap_or_default();
    let stderr = t2.join().unwrap_or_default();
    match status {
        Some(s) => Ok((s.code().unwrap_or(-1), stdout, stderr)),
        None => Err(format!("{bin} timed out after {timeout_ms}ms")),
    }
}

/// Invoke the Java routing shim via app_process (root, no Shizuku needed).
pub fn call(args: &[&str]) -> Result<Value, String> {
    let dex = moddir().join("bridge").join("bridge.dex");
    if !dex.exists() {
        return Err(format!("bridge.dex missing at {}", dex.display()));
    }
    let ap = if PathBuf::from("/system/bin/app_process64").exists() {
        "/system/bin/app_process64"
    } else {
        "/system/bin/app_process"
    };
    let mut full: Vec<String> = vec![
        "/system/bin".into(),
        "--nice-name=audioroute_bridge".into(),
        "com.audioroute.Bridge".into(),
    ];
    full.extend(args.iter().map(|s| s.to_string()));
    let refs: Vec<&str> = full.iter().map(|s| s.as_str()).collect();

    let mut cmd = Command::new(ap);
    cmd.args(&refs).env("CLASSPATH", dex.as_os_str());
    // reuse run() via a wrapper that sets env: simplest is inline spawn here
    let out = run_with_env(ap, &refs, &dex, 20000)?;
    let (code, stdout, stderr) = out;
    let start = stdout.find('{');
    let end = stdout.rfind('}');
    if let (Some(a), Some(b)) = (start, end) {
        if b > a {
            let v: Value = serde_json::from_str(&stdout[a..=b])
                .map_err(|e| format!("bridge JSON parse: {e}"))?;
            if code != 0 {
                let err = v.get("error").and_then(|e| e.as_str()).unwrap_or("bridge failed");
                return Err(err.to_string());
            }
            return Ok(v);
        }
    }
    Err(format!("bridge exited {code}: {} {}", stdout.trim(), stderr.trim()))
}

fn run_with_env(bin: &str, args: &[&str], dex: &PathBuf, timeout_ms: u64)
    -> Result<(i32, String, String), String>
{
    let mut child = Command::new(bin)
        .args(args)
        .env("CLASSPATH", dex.as_os_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn app_process: {e}"))?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = thread::spawn(move || { let mut s = String::new(); let _ = so.read_to_string(&mut s); s });
    let t2 = thread::spawn(move || { let mut s = String::new(); let _ = se.read_to_string(&mut s); s });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                if start.elapsed().as_millis() > timeout_ms as u128 {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("wait app_process: {e}")),
        }
    };
    let stdout = t1.join().unwrap_or_default();
    let stderr = t2.join().unwrap_or_default();
    match status {
        Some(s) => Ok((s.code().unwrap_or(-1), stdout, stderr)),
        None => Err("app_process timed out".into()),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Dev {
    pub name: String,
    #[serde(rename = "type")]
    pub dev_type: i32, // AudioDeviceInfo.TYPE_*
    pub address: String,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub phone_state: String,
    pub forces: BTreeMap<String, i32>,
    pub outputs: Vec<Dev>,
    pub inputs: Vec<Dev>,
    pub fingerprint: u64,
}

/// Cheap native watcher: no JVM spawn needed for polling.
pub fn snapshot() -> Snapshot {
    let dump = run("/system/bin/dumpsys", &["media.audio_policy"], 5000)
        .map(|(_, o, _)| o)
        .unwrap_or_default();
    parse_dump(&dump)
}

pub fn parse_dump(dump: &str) -> Snapshot {
    let mut s = Snapshot::default();
    let mut hasher = DefaultHasher::new();
    let mut section = 0u8; // 0=none, 1=outputs, 2=inputs
    let mut remaining = 0usize; // device entries left in the current section

    // Device types that are never useful to show in the UI
    const SKIP: &[i32] = &[0, 5, 6, 9, 10, 13, 14, 16, 17, 18, 20, 21, 23, 25, 28, 29];

    for line in dump.lines() {
        let t = line.trim();

        if t.starts_with("Phone state:") {
            s.phone_state = t.trim_start_matches("Phone state:").trim().to_string();
            t.hash(&mut hasher);
            continue;
        }
        if t.starts_with("Force use for") {
            if let Some((k, v)) = t.split_once(':') {
                let key = k.trim_start_matches("Force use for").trim().to_string();
                if let Ok(n) = v.trim().parse::<i32>() {
                    s.forces.insert(key, n);
                }
            }
            t.hash(&mut hasher);
            continue;
        }
        if t.starts_with("Available output devices") || t.starts_with("Available input devices") {
            section = if t.starts_with("Available output devices") { 1 } else { 2 };
            remaining = t
                .rsplit('(')
                .next()
                .and_then(|p| p.trim_end_matches(':').trim_end_matches(')').trim().parse::<usize>().ok())
                .unwrap_or(0);
            t.hash(&mut hasher);
            continue;
        }

        // End of device section: non-indented, non-empty line that isn't a header
        if section != 0 && !line.starts_with(' ') && !line.starts_with('\t') && !t.is_empty() {
            section = 0;
            continue;
        }

        // Only capture the declared number of entries per section; OEM dumps
        // indent later sections too, so indentation alone cannot end a section.
        if section != 0 && t.contains("{AUDIO_DEVICE_") {
            if remaining == 0 {
                section = 0;
                continue;
            }
            remaining -= 1;
            if let Some(pos) = t.find("{AUDIO_DEVICE_") {
                let rest = &t[pos + 1..];
                let name: String = rest.chars().take_while(|c| *c != ',' && *c != '}').collect();
                let address = rest
                    .find("@:")
                    .map(|i| rest[i + 2..].chars().take_while(|c| *c != '}').collect::<String>())
                    .unwrap_or_default();
                let dt = dev_type(&name);
                let bucket = if section == 1 { &mut s.outputs } else { &mut s.inputs };
                if !SKIP.contains(&dt) && !bucket.iter().any(|d| d.name == name && d.address == address) {
                    bucket.push(Dev { name, dev_type: dt, address });
                }
            }
            t.hash(&mut hasher);
            if remaining == 0 {
                section = 0;
            }
        } else if t.contains("Preferred") || t.contains("device role") || t.contains("Device role") {
            t.hash(&mut hasher);
        }
    }
    s.fingerprint = hasher.finish();
    s
}

/// AUDIO_DEVICE_* enum name -> public AudioDeviceInfo.TYPE_*
pub fn dev_type(name: &str) -> i32 {
    match name {
        "AUDIO_DEVICE_OUT_EARPIECE" => 1,
        "AUDIO_DEVICE_OUT_SPEAKER" => 2,
        "AUDIO_DEVICE_OUT_SPEAKER_SAFE" => 24,
        "AUDIO_DEVICE_OUT_WIRED_HEADSET" => 3,
        "AUDIO_DEVICE_OUT_WIRED_HEADPHONES" => 4,
        "AUDIO_DEVICE_OUT_LINE" => 5,
        "AUDIO_DEVICE_OUT_AUX_DIGITAL" | "AUDIO_DEVICE_OUT_HDMI" => 9,
        "AUDIO_DEVICE_OUT_HDMI_ARC" => 10,
        "AUDIO_DEVICE_OUT_USB_ACCESSORY" => 12,
        "AUDIO_DEVICE_OUT_USB_DEVICE" => 11,
        "AUDIO_DEVICE_OUT_USB_HEADSET" => 22,
        "AUDIO_DEVICE_OUT_DGTL_DOCK_HEADSET" | "AUDIO_DEVICE_OUT_ANLG_DOCK_HEADSET" => 13,
        "AUDIO_DEVICE_OUT_FM" => 14,
        "AUDIO_DEVICE_OUT_IP" => 20,
        "AUDIO_DEVICE_OUT_BUS" => 21,
        "AUDIO_DEVICE_OUT_HEARING_AID" => 23,
        "AUDIO_DEVICE_OUT_REMOTE_SUBMIX" => 25,
        "AUDIO_DEVICE_OUT_BLE_HEADSET" => 26,
        "AUDIO_DEVICE_OUT_BLE_SPEAKER" => 27,
        "AUDIO_DEVICE_OUT_BLE_BROADCAST" => 29,
        "AUDIO_DEVICE_IN_BUILTIN_MIC" | "AUDIO_DEVICE_IN_BACK_MIC" => 15,
        "AUDIO_DEVICE_IN_WIRED_HEADSET" => 3,
        "AUDIO_DEVICE_IN_BLUETOOTH_SCO_HEADSET" => 7,
        "AUDIO_DEVICE_IN_USB_ACCESSORY" => 12,
        "AUDIO_DEVICE_IN_USB_DEVICE" => 11,
        "AUDIO_DEVICE_IN_USB_HEADSET" => 22,
        "AUDIO_DEVICE_IN_BLE_HEADSET" => 26,
        "AUDIO_DEVICE_IN_FM_TUNER" => 16,
        "AUDIO_DEVICE_IN_TV_TUNER" => 17,
        "AUDIO_DEVICE_IN_LINE" => 5,
        "AUDIO_DEVICE_IN_AUX_DIGITAL" => 9,
        "AUDIO_DEVICE_IN_IP" => 20,
        "AUDIO_DEVICE_IN_BUS" => 21,
        "AUDIO_DEVICE_IN_REMOTE_SUBMIX" => 25,
        "AUDIO_DEVICE_IN_ECHO_REFERENCE" => 28,
        "AUDIO_DEVICE_IN_VOICE_CALL" | "AUDIO_DEVICE_IN_TELEPHONY_RX" => 18,
        _ => {
            if name.starts_with("AUDIO_DEVICE_OUT_BLUETOOTH_SCO") { 7 }
            else if name.starts_with("AUDIO_DEVICE_OUT_BLUETOOTH_A2DP") { 8 }
            else { 0 }
        }
    }
}

pub fn usage_name(u: usize) -> &'static str {
    match u {
        0 => "communications",
        1 => "media",
        2 => "record",
        3 => "dock",
        4 => "system",
        _ => "unknown",
    }
}
