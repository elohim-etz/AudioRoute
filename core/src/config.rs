use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub const DATA_DIR: &str = "/data/adb/audioroute";

pub fn data_dir() -> PathBuf {
    PathBuf::from(DATA_DIR)
}
pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}
pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}
pub fn pid_path() -> PathBuf {
    data_dir().join("daemon.pid")
}
pub fn log_path() -> PathBuf {
    data_dir().join("audioroute.log")
}

pub const INPUT_MODES: [&str; 5] = ["auto", "internal", "wired", "bt", "usb"];
pub const OUTPUT_MODES: [&str; 6] = ["auto", "speaker", "earpiece", "wired", "bt", "usb"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InputCfg {
    pub mode: String,
    pub address: String,
}
impl Default for InputCfg {
    fn default() -> Self {
        Self { mode: "auto".into(), address: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputCfg {
    pub mode: String,
    pub address: String,
    pub include_calls: bool,
}
impl Default for OutputCfg {
    fn default() -> Self {
        Self { mode: "auto".into(), address: String::new(), include_calls: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Guards {
    pub block_accessory_mic: bool,
    pub block_accessory_output: bool,
}
impl Default for Guards {
    fn default() -> Self {
        Self { block_accessory_mic: false, block_accessory_output: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Advanced {
    /// usage ("0".."4") -> forced config, applied via AudioSystem.setForceUse
    pub forces: BTreeMap<String, i32>,
    pub poll_ms: u64,
    pub heartbeat_ms: u64,
}
impl Default for Advanced {
    fn default() -> Self {
        Self { forces: BTreeMap::new(), poll_ms: 3000, heartbeat_ms: 30000 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub input: InputCfg,
    pub output: OutputCfg,
    pub guards: Guards,
    pub advanced: Advanced,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            input: InputCfg::default(),
            output: OutputCfg::default(),
            guards: Guards::default(),
            advanced: Advanced::default(),
        }
    }
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(path: PathBuf) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_json<T: Serialize>(path: PathBuf, val: &T) -> Result<(), String> {
    fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

impl Config {
    pub fn load() -> Self {
        load_json(config_path())
    }
    pub fn save(&self) -> Result<(), String> {
        save_json(config_path(), self)
    }
    pub fn policy_active(&self) -> bool {
        self.enabled
            && (self.input.mode != "auto"
                || self.output.mode != "auto"
                || self.guards.block_accessory_mic
                || self.guards.block_accessory_output
                || !self.advanced.forces.is_empty())
    }
}

/// Runtime bookkeeping so we can cleanly undo device-role blocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub input_applied: bool,
    pub output_applied: bool,
    pub forces_applied: bool,
    pub last_input_blocks: Vec<String>,  // "type|address" entries
    pub last_output_blocks: Vec<String>,
}
impl State {
    pub fn load() -> Self {
        load_json(state_path())
    }
    pub fn save(&self) -> Result<(), String> {
        save_json(state_path(), self)
    }
}
