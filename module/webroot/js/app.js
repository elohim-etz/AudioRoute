"use strict";

const MODID = "audio_route";
const BIN = `/data/adb/modules/${MODID}/bin/audioroute`;
const $ = (s) => document.querySelector(s);
const $$ = (s) => Array.from(document.querySelectorAll(s));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let seq = 0;
let demo = false;
let busy = false;
let lastStatus = null;

const FORCE_USAGES = [
  [0, "Communication"], [1, "Media"], [2, "Record"], [3, "Dock"], [4, "System"],
];
const FORCE_CONFIGS = [
  [0, "None"], [1, "Speaker"], [2, "Headphones"], [3, "BT SCO"], [4, "BT A2DP"],
  [5, "Wired accessory"], [10, "No BT A2DP"], [11, "System enforced"],
];
const TYPE_LABELS = {
  1: "Earpiece", 2: "Speaker", 3: "Wired headset", 4: "Wired headphones",
  5: "Line", 7: "BT SCO", 8: "BT A2DP", 9: "HDMI", 10: "HDMI ARC", 11: "USB device",
  12: "USB accessory", 13: "Dock", 15: "Built-in mic", 16: "FM tuner",
  18: "Telephony", 20: "IP", 21: "Bus", 22: "USB headset", 23: "Hearing aid",
  24: "Safe speaker", 25: "Remote submix", 26: "BLE headset", 27: "BLE speaker",
  28: "Echo ref", 29: "BLE broadcast",
};

/* ---------- bridge ---------- */

function exec(cmd) {
  return new Promise((resolve, reject) => {
    if (demo) return resolve(mockExec(cmd));
    const cb = `__ar_cb_${++seq}_${Date.now()}`;
    const timer = setTimeout(() => {
      delete window[cb];
      reject(new Error("exec timed out: " + cmd));
    }, 25000);
    window[cb] = (errno, stdout, stderr) => {
      clearTimeout(timer);
      delete window[cb];
      resolve({ errno, stdout: stdout || "", stderr: stderr || "" });
    };
    try {
      window.ksu.exec(cmd, "{}", cb);
    } catch (e) {
      clearTimeout(timer);
      delete window[cb];
      reject(e);
    }
  });
}

async function jexec(cmd) {
  const r = await exec(cmd);
  if (r.errno !== 0 && !r.stdout.trim().startsWith("{")) {
    throw new Error(r.stderr || r.stdout || `exit ${r.errno}`);
  }
  try { return JSON.parse(r.stdout); }
  catch { throw new Error("bad CLI output: " + r.stdout.slice(0, 140)); }
}

async function waitForBridge() {
  // The manager injects `ksu` asynchronously — retry before declaring it missing.
  for (let i = 0; i < 30; i++) {
    if (window.ksu && typeof window.ksu.exec === "function") return true;
    await sleep(100);
  }
  return false;
}

/* ---------- demo/preview mode (regular browser) ---------- */

const mockCfg = {
  enabled: true,
  input: { mode: "internal", address: "" },
  output: { mode: "speaker", address: "", include_calls: false },
  guards: { block_accessory_mic: true, block_accessory_output: false },
  advanced: { forces: {}, poll_ms: 3000, heartbeat_ms: 30000 },
};
function mockExec(cmd) {
  if (cmd.includes("status")) {
    return { errno: 0, stdout: JSON.stringify({
      version: "demo", daemon: { running: true, pid: 0 }, config: mockCfg,
      live: { phone_state: "AUDIO_MODE_NORMAL", forces: {},
        outputs: [{ name: "AUDIO_DEVICE_OUT_SPEAKER", type: 2, address: "" },
                  { name: "AUDIO_DEVICE_OUT_WIRED_HEADSET", type: 3, address: "" }],
        inputs: [{ name: "AUDIO_DEVICE_IN_BUILTIN_MIC", type: 15, address: "bottom" },
                 { name: "AUDIO_DEVICE_IN_WIRED_HEADSET", type: 3, address: "" }] },
    }), stderr: "" };
  }
  if (cmd.includes(" log")) return { errno: 0, stdout: "[demo] preview mode — no root bridge", stderr: "" };
  return { errno: 0, stdout: JSON.stringify({ ok: true, steps: ["demo: " + cmd] }), stderr: "" };
}

/* ---------- rendering ---------- */

function label(d) {
  return TYPE_LABELS[d.type] || d.name.replace(/^AUDIO_DEVICE_(OUT|IN)_/, "").replace(/_/g, " ").toLowerCase();
}

const USEFUL_TYPES = new Set([1, 2, 3, 4, 7, 8, 11, 12, 15, 22, 24, 26, 27]);

function renderChips(el, devs, activeType) {
  el.innerHTML = "";
  const useful = (devs || []).filter((d) => USEFUL_TYPES.has(d.type));
  if (!useful.length) {
    el.innerHTML = '<span class="chip muted">none</span>';
    return;
  }
  for (const d of useful) {
    const c = document.createElement("span");
    c.className = "chip" + (d.type === activeType ? " active" : "");
    c.textContent = label(d) + (d.address ? ` · ${d.address}` : "");
    el.appendChild(c);
  }
}

function modeActiveType(mode, input) {
  const m = input
    ? { internal: 15, wired: 3, bt: 7, usb: 22 }
    : { speaker: 2, earpiece: 1, wired: 3, bt: 8, usb: 22 };
  return m[mode];
}

function render(s) {
  lastStatus = s;
  const cfg = s.config;
  $("#master").checked = cfg.enabled;
  $("#block-mic").checked = cfg.guards.block_accessory_mic;
  $("#block-output").checked = cfg.guards.block_accessory_output;
  $("#calls").checked = cfg.output.include_calls;
  $("#poll").value = cfg.advanced.poll_ms;

  $$("#output-seg button").forEach((b) => b.classList.toggle("active", b.dataset.mode === cfg.output.mode));
  $$("#input-seg button").forEach((b) => b.classList.toggle("active", b.dataset.mode === cfg.input.mode));

  const dp = $("#daemon-pill");
  dp.textContent = s.daemon.running ? `guard: running (${s.daemon.pid})` : "guard: stopped";
  dp.className = "pill " + (s.daemon.running ? "ok" : "bad");
  $("#phone-state").textContent = (s.live.phone_state || "?").replace("AUDIO_MODE_", "").toLowerCase();
  $("#version-pill").textContent = "v" + s.version;
  $("#btn-daemon").textContent = s.daemon.running ? "Stop guard" : "Start guard";

  renderChips($("#out-chips"), s.live.outputs, modeActiveType(cfg.output.mode, false));
  renderChips($("#in-chips"), s.live.inputs, modeActiveType(cfg.input.mode, true));

  $("#output-hint").textContent = cfg.output.mode === "auto"
    ? "System decides (stock behaviour)."
    : `Playback is pinned to “${cfg.output.mode}” whenever that device is available.`;
  $("#input-hint").textContent = cfg.input.mode === "auto"
    ? "System decides (stock behaviour)."
    : `Recording is pinned to “${cfg.input.mode}” whenever that device is available.`;

  for (const [u] of FORCE_USAGES) {
    const sel = $("#force-" + u);
    if (sel) sel.value = String(cfg.advanced.forces[String(u)] ?? 0);
  }
}

async function refresh() {
  try {
    render(await jexec(`${BIN} status --json`));
  } catch (e) {
    toast("Status failed: " + e.message);
  }
}

/* ---------- actions ---------- */

function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(t._h);
  t._h = setTimeout(() => { t.hidden = true; }, 2600);
  try { if (!demo && window.ksu.toast) window.ksu.toast(msg); } catch {}
}

async function act(fn, okMsg) {
  if (busy) return;
  busy = true;
  document.body.classList.add("busy");
  try {
    await fn();
    if (okMsg) toast(okMsg);
    await refresh();
  } catch (e) {
    toast("✖ " + e.message);
  } finally {
    busy = false;
    document.body.classList.remove("busy");
  }
}

function reportToast(r) {
  if (r && r.ok === false) throw new Error((r.steps || []).slice(-1)[0] || r.error || "apply failed");
  if (r && r.waiting && r.waiting.length) toast("⏳ waiting for: " + r.waiting.join(", "));
}

/* ---------- init ---------- */

function buildForceGrid() {
  const grid = $("#force-grid");
  for (const [u, name] of FORCE_USAGES) {
    const row = document.createElement("div");
    row.className = "force-row";
    const lab = document.createElement("label");
    lab.textContent = name;
    const sel = document.createElement("select");
    sel.id = "force-" + u;
    for (const [v, cn] of FORCE_CONFIGS) {
      const o = document.createElement("option");
      o.value = String(v);
      o.textContent = `${cn} (${v})`;
      sel.appendChild(o);
    }
    row.append(lab, sel);
    grid.appendChild(row);
  }
}

function wire() {
  $("#master").addEventListener("change", (e) =>
    act(async () => reportToast(await jexec(`${BIN} set enabled ${e.target.checked ? "on" : "off"} --json`)),
      e.target.checked ? "Guard enabled" : "Guard disabled — stock routing"));

  $$("#output-seg button").forEach((b) => b.addEventListener("click", () =>
    act(async () => reportToast(await jexec(`${BIN} set output ${b.dataset.mode} --json`)),
      `Output → ${b.textContent}`)));

  $$("#input-seg button").forEach((b) => b.addEventListener("click", () =>
    act(async () => reportToast(await jexec(`${BIN} set input ${b.dataset.mode} --json`)),
      `Input → ${b.textContent}`)));

  $("#block-mic").addEventListener("change", (e) =>
    act(async () => reportToast(await jexec(`${BIN} set block-mic ${e.target.checked ? "on" : "off"} --json`))));
  $("#block-output").addEventListener("change", (e) =>
    act(async () => reportToast(await jexec(`${BIN} set block-output ${e.target.checked ? "on" : "off"} --json`))));
  $("#calls").addEventListener("change", (e) =>
    act(async () => reportToast(await jexec(`${BIN} set calls ${e.target.checked ? "on" : "off"} --json`))));
  $("#poll").addEventListener("change", (e) =>
    act(async () => jexec(`${BIN} set poll ${parseInt(e.target.value, 10) || 3000}`), "Watcher interval saved"));

  $("#btn-refresh").addEventListener("click", () => act(refresh));
  $("#btn-apply").addEventListener("click", () =>
    act(async () => reportToast(await jexec(`${BIN} apply --json`)), "Routing re-applied"));
  $("#btn-reset").addEventListener("click", () =>
    act(async () => reportToast(await jexec(`${BIN} reset --json`)), "Everything reset to auto"));
  $("#btn-daemon").addEventListener("click", () =>
    act(async () => {
      const running = lastStatus && lastStatus.daemon.running;
      await exec(`${BIN} ${running ? "stop" : "start"}`);
    }, "Guard toggled"));

  $("#btn-forces").addEventListener("click", () =>
    act(async () => {
      for (const [u] of FORCE_USAGES) {
        const v = parseInt($("#force-" + u).value, 10);
        await jexec(`${BIN} force ${u} ${v}`);
      }
    }, "Force-use matrix applied"));
  $("#btn-forces-reset").addEventListener("click", () =>
    act(async () => {
      for (const [u] of FORCE_USAGES) await jexec(`${BIN} force ${u} 0`);
    }, "Forces cleared"));

  $("#btn-log").addEventListener("click", async () => {
    try { $("#log").textContent = (await exec(`${BIN} log --tail 80`)).stdout || "(empty)"; }
    catch (e) { $("#log").textContent = e.message; }
  });
  $("#btn-presets").addEventListener("click", async () => {
    try { $("#log").textContent = JSON.stringify(await jexec(`${BIN} presets`), null, 2); }
    catch (e) { $("#log").textContent = e.message; }
  });
  $("#btn-copy-log").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText($("#log").textContent); toast("Log copied"); }
    catch { toast("Copy not available in this WebView"); }
  });

  document.addEventListener("visibilitychange", () => { if (!document.hidden && !busy) refresh(); });
  setInterval(() => { if (!document.hidden && !busy) refresh(); }, 7000);
}

(async function init() {
  buildForceGrid();
  wire();
  const ok = await waitForBridge();
  if (!ok) {
    demo = true;
    $("#bridge-error").hidden = false; // stays invisible until genuinely missing
  } else {
    try { window.ksu.fullScreen(true); } catch {}
    try { if (window.ksu.enableEdgeToEdge) window.ksu.enableEdgeToEdge(true); } catch {}
  }
  await refresh();
})();
