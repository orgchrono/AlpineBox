use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{bail, Context, Result};
use btv_schema::{
    load_toml, validate_all, BoardSpec, DeviceConfig, LedStatePreset, ProfileSpec, UserConfig,
};
use chrono::Local;
use clap::Subcommand;
use serde::Deserialize;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_interactive_ssh, run_ssh_command, stream_bytes_ssh};

#[derive(Debug, Subcommand)]
pub enum LedsAction {
    /// Mostra o estado atual dos LEDs na Box
    Status {
        #[arg(long)]
        host: Option<String>,
    },
    /// Inspeciona pinos disponiveis com poda deterministica via pinmux-pins/gpio
    Inspect {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Define modo e intensidade dos LEDs na Box
    Set {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value = "green_pure")]
        power_mode: String,
        #[arg(long, default_value_t = 100)]
        intensity: u8,
        #[arg(long, default_value = "activity")]
        net_mode: String,
    },
    /// Aplica um estado nomeado da tabela-verdade [[led_states]] (ex: green, lime, orange, red_weak, red_strong, off)
    State {
        #[arg(long)]
        host: Option<String>,
        name: String,
    },
    /// Aplica um papel semantico de LED ([led_semantics]: booting, online, busy, standby, shutdown, night)
    Semantic {
        #[arg(long)]
        host: Option<String>,
        role: String,
    },
    /// Executa ciclo visual pelos estados [[led_states]] com readback em debugfs
    TestCycle {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        delay: f32,
        #[arg(long, default_value = "all")]
        group: String,
    },
    /// Calibrador interativo deterministico em 4 etapas (Power/Net/All-Off + protecao eMMC/SD)
    Calibrate {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
        #[arg(long)]
        apply_board: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Importa arquivo JSON de calibracao (/tmp/btv-led-calibration.json) para boards/<placa>.toml
    Import {
        file: PathBuf,
        #[arg(long)]
        board: Option<String>,
    },
    /// Executa probe seguro (via GPIO ioctl, sem /dev/mem) na Box
    Probe {
        #[arg(long)]
        host: Option<String>,
    },
    /// Gera Device Tree Overlay (.dts e .dtbo se dtc existir) a partir do SSOT da placa
    GenDts {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn pick_host(ctx: &mut AppContext, host_opt: Option<&str>, quiet: bool) -> Result<String> {
    match host_opt {
        Some(h) if !h.trim().is_empty() => Ok(h.trim().to_string()),
        _ => Ok(discover_box_with_options(ctx, None, quiet)?
            .0
            .unwrap_or_else(|| resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip))),
    }
}

fn sync_led_script_and_conf(ctx: &AppContext, host: &str) -> Result<()> {
    let script = fs::read(ctx.root.join("assets/usr-local-bin/btv-led-ctl"))?;
    let leds_conf = ctx.plan.render_leds_conf();
    let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");

    let push_script = if ctx.config.device.user == "root" {
        "mkdir -p /usr/local/bin /etc/btv && cat > /usr/local/bin/btv-led-ctl && chown root:root /usr/local/bin/btv-led-ctl && chmod 755 /usr/local/bin/btv-led-ctl".to_string()
    } else {
        format!("cat > /tmp/btv-led-ctl.new && printf '%s\\n' '{pw}' | sudo -S sh -c 'mkdir -p /usr/local/bin /etc/btv && mv -f /tmp/btv-led-ctl.new /usr/local/bin/btv-led-ctl && chown root:root /usr/local/bin/btv-led-ctl && chmod 755 /usr/local/bin/btv-led-ctl'")
    };
    let out1 = stream_bytes_ssh(host, &ctx.config.device, &script, &push_script)?;
    if !out1.status.success() {
        bail!("Failed to upload btv-led-ctl: {}", String::from_utf8_lossy(&out1.stderr));
    }

    let push_conf = if ctx.config.device.user == "root" {
        "cat > /etc/btv/leds.conf && chown root:root /etc/btv/leds.conf && chmod 644 /etc/btv/leds.conf".to_string()
    } else {
        format!("cat > /tmp/btv-leds.conf.new && printf '%s\\n' '{pw}' | sudo -S sh -c 'mv -f /tmp/btv-leds.conf.new /etc/btv/leds.conf && chown root:root /etc/btv/leds.conf && chmod 644 /etc/btv/leds.conf'")
    };
    let out2 = stream_bytes_ssh(host, &ctx.config.device, leds_conf.as_bytes(), &push_conf)?;
    if !out2.status.success() {
        bail!("Failed to upload leds.conf: {}", String::from_utf8_lossy(&out2.stderr));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct CalibrationReportPayload {
    #[serde(default)]
    synthesized_states: Vec<LedStatePreset>,
}

fn escape_toml_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn format_led_states_toml(states: &[LedStatePreset]) -> String {
    let mut out = String::new();
    for (idx, st) in states.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let color = if st.color.is_empty() {
            st.name.as_str()
        } else {
            st.color.as_str()
        };
        let _ = writeln!(out, "[[led_states]]");
        let _ = writeln!(out, "name = \"{}\"", escape_toml_str(&st.name));
        let _ = writeln!(out, "group = \"{}\"", st.group.as_str());
        let _ = writeln!(out, "color = \"{}\"", escape_toml_str(color));
        if !st.description.is_empty() {
            let _ = writeln!(out, "description = \"{}\"", escape_toml_str(&st.description));
        }
        let _ = writeln!(out, "pins = [");
        for p in &st.pins {
            let _ = writeln!(
                out,
                "  {{ chip = \"{}\", line = {}, state = \"{}\" }},",
                escape_toml_str(&p.chip),
                p.line,
                p.state.as_str()
            );
        }
        let _ = writeln!(out, "]");
    }
    out
}

fn resolve_board_toml_path(boards_dir: &Path, board_id: &str) -> Result<PathBuf> {
    let direct = boards_dir.join(format!("{board_id}.toml"));
    if direct.is_file() {
        return Ok(direct);
    }
    if boards_dir.is_dir() {
        for entry in fs::read_dir(boards_dir)? {
            let p = entry?.path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml")
                && let Ok(spec) = load_toml::<BoardSpec>(&p)
                && spec.id == board_id
            {
                return Ok(p);
            }
        }
    }
    bail!("Board TOML for '{}' not found under '{}'", board_id, boards_dir.display())
}

pub fn apply_calibration_json_to_board_toml(
    board_toml_path: &Path,
    calibration_json_path: &Path,
    cfg: &UserConfig,
    profiles: &[ProfileSpec],
) -> Result<usize> {
    let raw_json = fs::read_to_string(calibration_json_path).with_context(|| {
        format!(
            "Failed to read calibration JSON '{}'",
            calibration_json_path.display()
        )
    })?;
    let payload: CalibrationReportPayload = serde_json::from_str(&raw_json).with_context(|| {
        format!(
            "Failed to parse calibration JSON '{}'",
            calibration_json_path.display()
        )
    })?;
    if payload.synthesized_states.is_empty() {
        bail!(
            "Calibration JSON '{}' contains no synthesized_states",
            calibration_json_path.display()
        );
    }

    let mut board: BoardSpec = load_toml(board_toml_path)
        .with_context(|| format!("Failed to load board '{}'", board_toml_path.display()))?;
    board.led_states = payload.synthesized_states.clone();
    validate_all(cfg, &board, profiles)
        .map_err(|e| anyhow::anyhow!("Calibration failed SSOT validation: {e}"))?;

    let raw_toml = fs::read_to_string(board_toml_path)?.replace("\r\n", "\n");
    let prefix = if let Some(pos) = raw_toml.find("\n[[led_states]]") {
        raw_toml[..pos].trim_end()
    } else if raw_toml.starts_with("[[led_states]]") {
        ""
    } else {
        raw_toml.trim_end()
    };

    let rendered = format_led_states_toml(&payload.synthesized_states);
    let updated = if prefix.is_empty() {
        rendered
    } else {
        format!("{prefix}\n\n{rendered}")
    };
    fs::write(board_toml_path, updated.as_bytes())?;

    let reloaded: BoardSpec = load_toml(board_toml_path)
        .with_context(|| format!("Round-trip reload failed for '{}'", board_toml_path.display()))?;
    validate_all(cfg, &reloaded, profiles)
        .map_err(|e| anyhow::anyhow!("Round-trip SSOT validation failed: {e}"))?;

    Ok(reloaded.led_states.len())
}

fn validate_ident(label: &str, val: &str) -> Result<()> {
    if val.is_empty()
        || !val
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("Invalid {label} '{val}': use ASCII letters, digits, '_' or '-'");
    }
    Ok(())
}

fn run_privileged_ssh(host: &str, cfg: &DeviceConfig, inner: &str) -> Result<Output> {
    let pw = cfg.ssh_password.replace('\'', "'\\''");
    let cmd = if cfg.user == "root" {
        inner.to_string()
    } else {
        format!(
            "printf '%s\\n' '{pw}' | sudo -S sh -c '{}'",
            inner.replace('\'', "'\\''")
        )
    };
    run_ssh_command(host, cfg, &cmd)
}

pub fn handle_leds_capture(
    ctx: &mut AppContext,
    action: LedsAction,
    quiet: bool,
) -> Result<String> {
    let mut captured = String::new();
    match action {
        LedsAction::GenDts { out } => {
            let out_dts = out.unwrap_or_else(|| ctx.root.join(".btv").join("btv-leds-overlay.dts"));
            if let Some(parent) = out_dts.parent() {
                fs::create_dir_all(parent)?;
            }
            let dts = ctx.plan.render_leds_dts_overlay();
            fs::write(&out_dts, dts)?;
            let _ = writeln!(captured, "[leds] DTS overlay gerado em '{}'", out_dts.display());

            let dtbo_path = Path::new(&out_dts).with_extension("dtbo");
            if let Ok(res) = Command::new("dtc")
                .args(["-@", "-I", "dts", "-O", "dtb", "-o"])
                .arg(&dtbo_path)
                .arg(&out_dts)
                .output()
                && res.status.success()
            {
                let _ = writeln!(captured, "[leds] Compilado para '{}'", dtbo_path.display());
            }
            if !quiet {
                print!("{captured}");
            }
        }
        LedsAction::Status { host } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            let out = run_ssh_command(
                &ip,
                &ctx.config.device,
                "/usr/bin/python3 /usr/local/bin/btv-led-ctl --status",
            )?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            captured.push_str(&stdout);
            if !quiet {
                print!("{stdout}");
            }
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !stderr.trim().is_empty() {
                    let _ = writeln!(captured, "{stderr}");
                    if !quiet {
                        eprintln!("{stderr}");
                    }
                }
            }
        }
        LedsAction::Inspect { host, json } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let flag = if json { "--inspect-json" } else { "--inspect" };
            let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl {flag}");
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            captured.push_str(&stdout);
            if !quiet {
                print!("{stdout}");
            }
            if !out.status.success() {
                bail!("LED inspect failed: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
        LedsAction::Set {
            host,
            power_mode,
            intensity,
            net_mode,
        } => {
            validate_ident("power_mode", &power_mode)?;
            validate_ident("net_mode", &net_mode)?;
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let inner = format!(
                "/usr/bin/python3 /usr/local/bin/btv-led-ctl --mode {power_mode} {} {net_mode}",
                intensity.clamp(5, 100)
            );
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            if !out.status.success() {
                bail!("Failed to set LED mode: {}", String::from_utf8_lossy(&out.stderr));
            }
            let _ = writeln!(
                captured,
                "[leds] Aplicado: power_mode={power_mode}, intensity={intensity}%, net_mode={net_mode}"
            );
            if !quiet {
                print!("{captured}");
            }
        }
        LedsAction::State { host, name } => {
            validate_ident("state", &name)?;
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl --state {name}");
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            captured.push_str(&stdout);
            if !quiet {
                print!("{stdout}");
            }
            if !out.status.success() {
                bail!("Failed to set LED state '{name}': {}", String::from_utf8_lossy(&out.stderr));
            }
        }
        LedsAction::Semantic { host, role } => {
            let normalized = role.trim().to_ascii_lowercase();
            let flag = match normalized.as_str() {
                "booting" | "online" | "wake" | "busy" | "standby" | "shutdown" | "night"
                | "all-off" => normalized.as_str(),
                "all_off" => "all-off",
                _ => bail!(
                    "Invalid semantic LED role '{role}': expected booting, online, wake, busy, standby, shutdown, night, or all-off"
                ),
            };
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl --{flag}");
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            if !out.status.success() {
                bail!(
                    "Failed to apply semantic LED role '{flag}': {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            let msg = format!("[leds] Papel semantico aplicado: {flag}");
            let _ = writeln!(captured, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        }
        LedsAction::TestCycle { host, delay, group } => {
            let g_norm = group.trim().to_ascii_lowercase();
            if !matches!(g_norm.as_str(), "all" | "power" | "net") {
                bail!("Invalid group '{group}': expected all, power, or net");
            }
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let clamped = delay.clamp(0.2, 10.0);
            let inner = format!(
                "/usr/bin/python3 /usr/local/bin/btv-led-ctl --test-cycle {clamped:.1} {g_norm}"
            );
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            captured.push_str(&stdout);
            if !quiet {
                print!("{stdout}");
            }
            if !out.status.success() {
                bail!("LED test-cycle failed: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
        LedsAction::Calibrate {
            host,
            all_free,
            apply_board,
            out,
        } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let extra = if all_free { " --all-free" } else { "" };
            let cmd = if ctx.config.device.user == "root" {
                format!("/usr/bin/python3 -u /usr/local/bin/btv-led-ctl --calibrate{extra}")
            } else {
                format!("sudo /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --calibrate{extra}")
            };
            run_interactive_ssh(&ip, &ctx.config.device, Some(&cmd))?;

            let fetch = run_ssh_command(
                &ip,
                &ctx.config.device,
                "cat /tmp/btv-led-calibration.json 2>/dev/null || true",
            )?;
            let raw_json = String::from_utf8_lossy(&fetch.stdout);
            let trimmed = raw_json.trim();
            if !trimmed.is_empty() {
                let save_path = match out {
                    Some(p) => p,
                    None => {
                        let ts = Local::now().format("%Y%m%d_%H%M%S");
                        ctx.root
                            .join(".btv")
                            .join(format!("led-calibration-{}-{ts}.json", ctx.board.id))
                    }
                };
                if let Some(parent) = save_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&save_path, format!("{trimmed}\n"))?;
                let _ = writeln!(captured, "[leds] Calibracao salva em '{}'", save_path.display());
                if !quiet {
                    println!("[leds] Calibracao salva em '{}'", save_path.display());
                }
                if apply_board {
                    let parsed: CalibrationReportPayload =
                        serde_json::from_str(trimmed).unwrap_or(CalibrationReportPayload {
                            synthesized_states: Vec::new(),
                        });
                    if parsed.synthesized_states.is_empty() {
                        let msg = "[aviso] Calibracao sem estados sintetizados; board TOML mantido inalterado.";
                        let _ = writeln!(captured, "{msg}");
                        if !quiet {
                            println!("{msg}");
                        }
                    } else {
                        let board_toml =
                            resolve_board_toml_path(&ctx.root.join("boards"), &ctx.board.id)?;
                        let count = apply_calibration_json_to_board_toml(
                            &board_toml,
                            &save_path,
                            &ctx.config,
                            &ctx.profiles,
                        )?;
                        let msg = format!(
                            "[leds] Gravados {count} estados [[led_states]] no SSOT '{}'",
                            board_toml.display()
                        );
                        let _ = writeln!(captured, "{msg}");
                        if !quiet {
                            println!("{msg}");
                        }
                    }
                }
            }
        }
        LedsAction::Import { file, board } => {
            let board_id = board.as_deref().unwrap_or(&ctx.board.id);
            let board_toml = resolve_board_toml_path(&ctx.root.join("boards"), board_id)?;
            let board_spec: BoardSpec = load_toml(&board_toml)?;
            let mut tmp_cfg = ctx.config.clone();
            tmp_cfg.board = board_spec.id;
            let count =
                apply_calibration_json_to_board_toml(&board_toml, &file, &tmp_cfg, &ctx.profiles)?;
            let msg = format!(
                "[leds] Importados {count} estados [[led_states]] de '{}' para '{}'",
                file.display(),
                board_toml.display()
            );
            let _ = writeln!(captured, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        }
        LedsAction::Probe { host } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let cmd = if ctx.config.device.user == "root" {
                "/usr/bin/python3 -u /usr/local/bin/btv-led-ctl --probe"
            } else {
                "sudo /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --probe"
            };
            run_interactive_ssh(&ip, &ctx.config.device, Some(cmd))?;
        }
    }
    Ok(captured)
}

pub fn handle_leds(ctx: &mut AppContext, action: LedsAction) -> Result<()> {
    handle_leds_capture(ctx, action, false).map(|_| ())
}
