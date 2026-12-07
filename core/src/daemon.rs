use crate::bridge;
use crate::config::{self, Config, State};
use crate::policy;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn log(msg: &str) {
    let path = config::log_path();
    let _ = fs::create_dir_all(config::data_dir());
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            if let Ok(body) = fs::read_to_string(&path) {
                let keep = &body[body.len().saturating_sub(128 * 1024)..];
                let _ = fs::write(&path, keep);
            }
        }
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", now_secs(), msg);
    }
}

pub fn status() -> (bool, u32) {
    if let Ok(s) = fs::read_to_string(config::pid_path()) {
        if let Ok(pid) = s.trim().parse::<u32>() {
            if pid > 0 && PathBuf::from(format!("/proc/{pid}")).exists() {
                return (true, pid);
            }
        }
    }
    (false, 0)
}

pub fn start() -> Result<(), String> {
    if status().0 {
        return Ok(());
    }
    let bin = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = config::data_dir().join("daemon.out");
    let _ = fs::create_dir_all(config::data_dir());
    let cmd = format!("nohup '{}' daemon >>'{}' 2>&1 &", bin.display(), out.display());
    Command::new("/system/bin/sh")
        .arg("-c")
        .arg(&cmd)
        .status()
        .map_err(|e| format!("start daemon: {e}"))?;
    Ok(())
}

pub fn stop() {
    if let (true, pid) = status() {
        let _ = Command::new("/system/bin/sh").arg("-c").arg(format!("kill {pid}")).status();
    }
    let _ = fs::remove_file(config::pid_path());
}

fn mtime(p: PathBuf) -> Option<SystemTime> {
    fs::metadata(p).ok().and_then(|m| m.modified().ok())
}

pub fn run(once: bool) {
    if !once && status().0 {
        eprintln!("audioroute daemon already running");
        return;
    }
    let _ = fs::create_dir_all(config::data_dir());
    let _ = fs::write(config::pid_path(), std::process::id().to_string());
    log("daemon started");

    let mut cfg = Config::load();
    let mut cfg_mtime = mtime(config::config_path());
    let mut last_fp: u64 = 0;
    let mut last_apply = Instant::now() - Duration::from_secs(3600);

    loop {
        let m = mtime(config::config_path());
        if m != cfg_mtime {
            cfg = Config::load();
            cfg_mtime = m;
            last_fp = 0; // force re-evaluation
            log("config reloaded");
        }

        let snap = bridge::snapshot();
        let changed = snap.fingerprint != 0 && snap.fingerprint != last_fp;
        let due = cfg.policy_active()
            && last_apply.elapsed().as_millis() >= cfg.advanced.heartbeat_ms as u128;

        if changed || due {
            let mut st = State::load();
            let report = policy::apply(&cfg, &mut st);
            let ok = report.get("ok").and_then(|o| o.as_bool()).unwrap_or(false);
            log(&format!("apply ok={ok} {}", report.get("waiting").map(|w| w.to_string()).unwrap_or_default()));
            if snap.fingerprint != 0 {
                last_fp = snap.fingerprint;
            }
            last_apply = Instant::now();
        }

        if once {
            break;
        }
        thread::sleep(Duration::from_millis(cfg.advanced.poll_ms.clamp(500, 60000)));
    }

    let _ = fs::remove_file(config::pid_path());
    log("daemon stopped");
}
