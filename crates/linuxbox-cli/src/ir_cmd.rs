use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use linuxbox_schema::{load_remote, validate_remote, RemoteActionsSpec, RemoteSpec};
use serde::Deserialize;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_interactive_ssh, run_remote_python, run_ssh_command};

#[derive(Debug, Subcommand)]
pub enum IrAction {
    /// Captura scancodes IR ao vivo (NEC) pressionando teclas no controle fisico
    Capture {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 25)]
        duration: u64,
        #[arg(long, default_value = "custom-remote")]
        remote_id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Exibe mapa dual-mode LinuxTV vs PCBox definido em remotes/<id>.toml
    Map {
        #[arg(long)]
        remote: Option<String>,
    },
    /// Audita ir-mouse-daemon, /etc/linuxbox/ir-actions.json, keymaps e receptor /dev/input/event*
    Test {
        #[arg(long)]
        host: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
struct CaptureJsonPayload {
    ok: bool,
    #[serde(default)]
    error: String,
    #[serde(default = "default_proto")]
    protocol: String,
    #[serde(default)]
    events: Vec<serde_json::Value>,
    #[serde(default)]
    scancodes: HashMap<String, String>,
}

fn default_proto() -> String {
    "nec".to_string()
}

fn pick_host(ctx: &mut AppContext, host_opt: Option<&str>) -> Result<String> {
    match host_opt {
        Some(h) if !h.trim().is_empty() => Ok(h.trim().to_string()),
        _ => {
            if let (Some(found), _) = discover_box_with_options(ctx, None, true)? {
                Ok(found)
            } else {
                Ok(resolve_ssh_target(
                    None,
                    &ctx.config.device,
                    &ctx.state.last_discovered_ip,
                ))
            }
        }
    }
}

pub fn render_ir_map_table(spec: &RemoteSpec) -> String {
    let mut keys: Vec<String> = spec
        .actions
        .linuxtv
        .keys()
        .chain(spec.actions.pcbox.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();

    let mut out = format!(
        "Remote: {} ({}) | protocol={} variant={} keymap={}\n\
         {:<18} {:<24} {:<24}\n\
         {}\n",
        spec.id,
        spec.name,
        spec.protocol,
        spec.variant,
        spec.keymap_file,
        "LINUX_KEY",
        "LINUXTV_ACTION",
        "PCBOX_ACTION",
        "-".repeat(68)
    );
    for k in keys {
        let ltv = spec
            .actions
            .linuxtv
            .get(&k)
            .map(String::as_str)
            .unwrap_or("-");
        let pc = spec
            .actions
            .pcbox
            .get(&k)
            .map(String::as_str)
            .unwrap_or("-");
        out.push_str(&format!("{k:<18} {ltv:<24} {pc:<24}\n"));
    }
    out
}

pub fn handle_ir(ctx: &mut AppContext, action: IrAction) -> Result<()> {
    match action {
        IrAction::Map { remote } => {
            let rem_id = remote
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| ctx.plan.effective_remote_id());
            let spec = load_remote(&ctx.root.join("remotes"), &rem_id)
                .with_context(|| format!("Failed to load remote '{rem_id}'"))?;
            validate_remote(&spec)
                .map_err(|e| anyhow::anyhow!("Invalid remote '{rem_id}': {e}"))?;
            print!("{}", render_ir_map_table(&spec));
        }
        IrAction::Capture {
            host,
            duration,
            remote_id,
            out,
        } => {
            let ip = pick_host(ctx, host.as_deref())?;
            println!(
                "[ir] Pressione as teclas no controle IR em {ip} durante {duration}s..."
            );
            let cap_cmd = if ctx.config.device.user == "root" {
                format!(
                    "/usr/bin/python3 -u /usr/local/bin/ir-mouse-daemon --capture-json {duration} > /tmp/linuxbox-ir-capture.raw"
                )
            } else {
                format!(
                    "sudo /usr/bin/python3 -u /usr/local/bin/ir-mouse-daemon --capture-json {duration} > /tmp/linuxbox-ir-capture.raw"
                )
            };
            run_interactive_ssh(&ip, &ctx.config.device, Some(&cap_cmd))?;

            let fetched = run_ssh_command(
                &ip,
                &ctx.config.device,
                "cat /tmp/linuxbox-ir-capture.raw 2>/dev/null; rm -f /tmp/linuxbox-ir-capture.raw 2>/dev/null || true",
            )?;
            let raw = String::from_utf8_lossy(&fetched.stdout);
            let json_line = raw
                .lines()
                .find_map(|l| l.strip_prefix("LINUXBOX_IR_CAPTURE_JSON:"))
                .ok_or_else(|| anyhow::anyhow!("Missing LINUXBOX_IR_CAPTURE_JSON marker in capture output"))?;
            let parsed: CaptureJsonPayload = serde_json::from_str(json_line)?;
            if !parsed.ok {
                bail!("IR capture failed: {}", parsed.error);
            }
            println!(
                "[ir] Protocolo: {} | Eventos: {} | Scancodes distintos: {}",
                parsed.protocol,
                parsed.events.len(),
                parsed.scancodes.len()
            );
            let mut sorted: Vec<(&String, &String)> = parsed.scancodes.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            for (sc, key_name) in &sorted {
                let disp = if key_name.is_empty() { "KEY_UNKNOWN" } else { key_name.as_str() };
                println!("  {sc:<12} -> {disp}");
            }

            if let Some(out_path) = out {
                let mut scancodes_map = BTreeMap::new();
                for (sc, key_name) in sorted {
                    let eff_key = if key_name.trim().is_empty() {
                        "KEY_UNKNOWN".to_string()
                    } else {
                        key_name.trim().to_string()
                    };
                    scancodes_map.insert(sc.clone(), eff_key);
                }
                let rem_spec = RemoteSpec {
                    id: remote_id.clone(),
                    name: format!("Captured IR Remote ({remote_id})"),
                    description: format!("Captured live from {ip}"),
                    protocol: parsed.protocol.clone(),
                    variant: parsed.protocol,
                    keymap_file: format!("{remote_id}.toml"),
                    power_scancodes: vec![0x40404d],
                    scancodes: scancodes_map,
                    actions: RemoteActionsSpec::default(),
                };
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let toml_txt = toml::to_string_pretty(&rem_spec)?;
                fs::write(&out_path, toml_txt.replace("\r\n", "\n"))?;
                println!("[ir] RemoteSpec salvo em '{}'", out_path.display());
            }
        }
        IrAction::Test { host } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let py = r#"import glob, json, os, subprocess
out = {
    "daemon_running": False,
    "init_default": os.path.islink("/etc/runlevels/default/ir-remote"),
    "ir_actions_exists": os.path.isfile("/etc/linuxbox/ir-actions.json"),
    "linuxtv_keys": 0,
    "pcbox_keys": 0,
    "keymaps": sorted(os.listdir("/etc/rc_keymaps")) if os.path.isdir("/etc/rc_keymaps") else [],
    "devices": [],
    "last_events": [],
}
ps = subprocess.run(["pgrep", "-af", "ir-mouse-daemon"], capture_output=True, text=True)
out["daemon_running"] = (ps.returncode == 0 and bool(ps.stdout.strip()))
if out["ir_actions_exists"]:
    data = json.load(open("/etc/linuxbox/ir-actions.json", encoding="utf-8"))
    modes = data.get("modes") if isinstance(data.get("modes"), dict) else data
    out["linuxtv_keys"] = len(modes.get("linuxtv", {}))
    out["pcbox_keys"] = len(modes.get("pcbox", {}))
if os.path.isfile("/run/linuxbox-ir-last.json"):
    try:
        ev = json.load(open("/run/linuxbox-ir-last.json", encoding="utf-8", errors="ignore"))
        if isinstance(ev, list):
            out["last_events"] = ev[-5:]
    except Exception:
        pass
for ev in sorted(glob.glob("/dev/input/event*")):
    name_f = f"/sys/class/input/{os.path.basename(ev)}/device/name"
    real = os.path.realpath(f"/sys/class/input/{os.path.basename(ev)}/device").lower()
    nm = open(name_f, encoding="utf-8", errors="ignore").read().strip() if os.path.isfile(name_f) else ""
    if "/rc/" in real or any(t in nm.lower() for t in ("ir", "rockchip", "gpio-keys", "adc-keys")):
        out["devices"].append({"event": ev, "name": nm})
print("LINUXBOX_IR_TEST_JSON:" + json.dumps(out))
"#;
            let res = run_remote_python(&ip, &ctx.config.device, py, true)?;
            if !res.status.success() {
                bail!("IR remote test failed on {ip}: {}", String::from_utf8_lossy(&res.stderr));
            }
            let stdout = String::from_utf8_lossy(&res.stdout);
            let line = stdout
                .lines()
                .find_map(|l| l.strip_prefix("LINUXBOX_IR_TEST_JSON:"))
                .ok_or_else(|| anyhow::anyhow!("Missing LINUXBOX_IR_TEST_JSON output"))?;
            let val: serde_json::Value = serde_json::from_str(line)?;
            let daemon_ok = val["daemon_running"].as_bool().unwrap_or(false);
            let actions_ok = val["ir_actions_exists"].as_bool().unwrap_or(false);
            let ltv_k = val["linuxtv_keys"].as_u64().unwrap_or(0);
            let pc_k = val["pcbox_keys"].as_u64().unwrap_or(0);
            println!(
                "[ir-test] host={ip} | daemon={daemon_ok} | init_default={} | actions={actions_ok} (linuxtv={ltv_k}, pcbox={pc_k})",
                val["init_default"].as_bool().unwrap_or(false)
            );
            println!("[ir-test] keymaps={}", val["keymaps"]);
            println!("[ir-test] devices={}", val["devices"]);
            if val["last_events"].as_array().is_some_and(|a| !a.is_empty()) {
                println!("[ir-test] last_events={}", val["last_events"]);
            }
            if !daemon_ok || !actions_ok || ltv_k == 0 || pc_k == 0 {
                bail!("IR subsystem audit failed on {ip}");
            }
        }
    }
    Ok(())
}
