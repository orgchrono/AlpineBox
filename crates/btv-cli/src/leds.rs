use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{bail, Context, Result};
use btv_schema::{
    load_toml, validate_all, BoardSpec, DeviceConfig, LedGroup, LedPinDrive, LedStatePreset,
    ProfileSpec, UserConfig,
};
use chrono::Local;
use clap::Subcommand;
use serde::Deserialize;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::led_vision::{run_camera_calibration, CameraCalibOptions};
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
    /// Sondagem eletrica nao-destrutiva (HIGH/LOW -> Hi-Z -> read) para ranquear pinos com carga LED real
    ElectricalProbe {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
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
    /// Aplica um papel semantico de LED ([led_semantics]: booting, online, busy, warning, standby, shutdown, night)
    Semantic {
        #[arg(long)]
        host: Option<String>,
        role: String,
    },
    /// Aplica ou lista presets prontos de comportamento de LEDs (standard, cinema, stealth, night_dim, diagnostic)
    Preset {
        #[arg(long)]
        host: Option<String>,
        name: Option<String>,
        #[arg(long)]
        list: bool,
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
    /// Calibrador interativo deterministico em 4 etapas (Power/Net/All-Off + busca binaria + camera HTTP)
    Calibrate {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
        #[arg(long)]
        binary: bool,
        #[arg(long, default_value = "all")]
        window: String,
        #[arg(long)]
        pins: Option<String>,
        #[arg(long)]
        camera: Option<String>,
        #[arg(long, default_value_t = 350)]
        settle_ms: u64,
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
    target_window: Option<String>,
    #[serde(default)]
    synthesized_states: Vec<LedStatePreset>,
}

fn merge_scoped_led_states(
    existing: &[LedStatePreset],
    incoming: &[LedStatePreset],
    target_group: LedGroup,
) -> Vec<LedStatePreset> {
    let mut merged: Vec<LedStatePreset> = existing
        .iter()
        .filter(|st| st.group != target_group && st.group != LedGroup::All)
        .cloned()
        .collect();

    for st in incoming {
        if st.group == target_group {
            merged.push(st.clone());
        }
    }

    let power_off_pins = merged
        .iter()
        .find(|st| st.group == LedGroup::Power && (st.name == "power_off" || st.color == "off"))
        .map(|st| &st.pins);
    let net_off_pins = merged
        .iter()
        .find(|st| st.group == LedGroup::Net && (st.name == "net_off" || st.color == "off"))
        .map(|st| &st.pins);

    if let (Some(p_pins), Some(n_pins)) = (power_off_pins, net_off_pins) {
        let mut combined: Vec<LedPinDrive> = Vec::new();
        let upsert = |dst: &mut Vec<LedPinDrive>, src: &LedPinDrive| {
            if let Some(pos) = dst
                .iter()
                .position(|x| x.chip == src.chip && x.line == src.line)
            {
                dst[pos] = src.clone();
            } else {
                dst.push(src.clone());
            }
        };
        if target_group == LedGroup::Power {
            for p in n_pins {
                upsert(&mut combined, p);
            }
            for p in p_pins {
                upsert(&mut combined, p);
            }
        } else {
            for p in p_pins {
                upsert(&mut combined, p);
            }
            for p in n_pins {
                upsert(&mut combined, p);
            }
        }
        merged.push(LedStatePreset {
            name: "off".into(),
            group: LedGroup::All,
            color: "all_off".into(),
            description: "Apaga completamente todos os LEDs (Power e Net)".into(),
            pins: combined,
        });
    } else if let Some(explicit_off) = incoming
        .iter()
        .find(|st| st.group == LedGroup::All && st.name == "off")
        .or_else(|| {
            existing
                .iter()
                .find(|st| st.group == LedGroup::All && st.name == "off")
        })
    {
        merged.push(explicit_off.clone());
    }

    for st in incoming {
        if st.group == LedGroup::All && st.name != "off" {
            merged.push(st.clone());
        }
    }
    for st in existing {
        if st.group == LedGroup::All
            && st.name != "off"
            && !merged.iter().any(|m| m.name == st.name)
        {
            merged.push(st.clone());
        }
    }

    merged.sort_by_key(|st| match st.group {
        LedGroup::Power => 0u8,
        LedGroup::Net => 1u8,
        LedGroup::All => 2u8,
    });
    merged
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
            if let Some(duty) = p.duty {
                let _ = writeln!(
                    out,
                    "  {{ chip = \"{}\", line = {}, state = \"{}\", duty = {} }},",
                    escape_toml_str(&p.chip),
                    p.line,
                    p.state.as_str(),
                    duty
                );
            } else {
                let _ = writeln!(
                    out,
                    "  {{ chip = \"{}\", line = {}, state = \"{}\" }},",
                    escape_toml_str(&p.chip),
                    p.line,
                    p.state.as_str()
                );
            }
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
    let next_states = match payload.target_window.as_deref().map(str::trim) {
        Some("net") => merge_scoped_led_states(
            &board.led_states,
            &payload.synthesized_states,
            LedGroup::Net,
        ),
        Some("power") => merge_scoped_led_states(
            &board.led_states,
            &payload.synthesized_states,
            LedGroup::Power,
        ),
        _ => payload.synthesized_states.clone(),
    };
    board.led_states = next_states.clone();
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

    let rendered = format_led_states_toml(&next_states);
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

fn parse_pins_tuples(raw: &str) -> Result<Vec<(String, u32)>> {
    let mut parsed = Vec::new();
    for tok in raw.split(',') {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((chip, line_str)) = trimmed.split_once(':') else {
            bail!("Invalid pin '{trimmed}' in --pins: expected gpiochip<0-3>:<0-31>");
        };
        let chip = chip.trim();
        if !matches!(chip, "gpiochip0" | "gpiochip1" | "gpiochip2" | "gpiochip3") {
            bail!("Invalid GPIO chip '{chip}' in --pins");
        }
        let line: u32 = line_str
            .trim()
            .parse()
            .with_context(|| format!("Invalid GPIO line in --pins: '{trimmed}'"))?;
        if line >= 32 {
            bail!("Invalid GPIO line {line} in --pins (must be 0..31)");
        }
        parsed.push((chip.to_string(), line));
    }
    if parsed.is_empty() {
        bail!("--pins cannot be empty");
    }
    Ok(parsed)
}

fn save_and_maybe_apply_calibration(
    ctx: &AppContext,
    raw_json: &str,
    apply_board: bool,
    out: Option<PathBuf>,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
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
                target_window: None,
                synthesized_states: Vec::new(),
            });
        if parsed.synthesized_states.is_empty() {
            let msg = "[aviso] Calibracao sem estados sintetizados; board TOML mantido inalterado.";
            let _ = writeln!(captured, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        } else {
            let board_toml = resolve_board_toml_path(&ctx.root.join("boards"), &ctx.board.id)?;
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
        LedsAction::ElectricalProbe { host, all_free, json } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let flag = if json {
                "--electrical-probe-json"
            } else {
                "--electrical-probe"
            };
            let extra = if all_free { " --all-free" } else { "" };
            let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl {flag}{extra}");
            let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            captured.push_str(&stdout);
            if !quiet {
                print!("{stdout}");
            }
            if !out.status.success() {
                bail!(
                    "LED electrical-probe failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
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
                "booting" | "online" | "wake" | "busy" | "warning" | "standby" | "shutdown"
                | "night" | "all-off" => normalized.as_str(),
                "all_off" => "all-off",
                _ => bail!(
                    "Invalid semantic LED role '{role}': expected booting, online, wake, busy, warning, standby, shutdown, night, or all-off"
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
        LedsAction::Preset { host, name, list } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            if list || name.is_none() {
                let out = run_ssh_command(
                    &ip,
                    &ctx.config.device,
                    "/usr/bin/python3 /usr/local/bin/btv-led-ctl --list-presets",
                )?;
                let stdout = String::from_utf8_lossy(&out.stdout);
                captured.push_str(&stdout);
                if !quiet {
                    print!("{stdout}");
                }
                if !out.status.success() {
                    bail!("Failed to list LED presets: {}", String::from_utf8_lossy(&out.stderr));
                }
            } else if let Some(preset_name) = name {
                let normalized = preset_name.trim().to_ascii_lowercase();
                validate_ident("preset", &normalized)?;
                let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl --preset {normalized}");
                let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
                let stdout = String::from_utf8_lossy(&out.stdout);
                captured.push_str(&stdout);
                if !quiet {
                    print!("{stdout}");
                }
                if !out.status.success() {
                    bail!(
                        "Failed to apply LED preset '{normalized}': {}",
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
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
            binary,
            window,
            pins,
            camera,
            settle_ms,
            apply_board,
            out,
        } => {
            let win_norm = window.trim().to_ascii_lowercase();
            if !matches!(win_norm.as_str(), "all" | "power" | "net") {
                bail!("Invalid --window '{window}': expected all, power, or net");
            }
            let parsed_tuples = match pins.as_deref() {
                Some(raw) => Some(parse_pins_tuples(raw)?),
                None => None,
            };
            let clean_pins = parsed_tuples.as_ref().map(|v| {
                v.iter()
                    .map(|(c, l)| format!("{c}:{l}"))
                    .collect::<Vec<_>>()
                    .join(",")
            });
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;

            if let Some(cam_url) = camera {
                let opts = CameraCalibOptions {
                    host: ip,
                    window: win_norm,
                    explicit_pins: parsed_tuples,
                    all_free,
                    camera_url: cam_url,
                    settle_ms,
                };
                let (payload, cam_log) = run_camera_calibration(ctx, &opts, quiet)?;
                captured.push_str(&cam_log);
                let json_pretty = serde_json::to_string_pretty(&payload)?;
                save_and_maybe_apply_calibration(
                    ctx,
                    &json_pretty,
                    apply_board,
                    out,
                    quiet,
                    &mut captured,
                )?;
            } else {
                let _ = settle_ms;
                let mut extra = format!(" --window {win_norm}");
                if let Some(ref p_csv) = clean_pins {
                    extra.push_str(&format!(" --pins {p_csv}"));
                }
                if all_free {
                    extra.push_str(" --all-free");
                }
                if binary {
                    extra.push_str(" --binary");
                }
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
                save_and_maybe_apply_calibration(
                    ctx,
                    &raw_json,
                    apply_board,
                    out,
                    quiet,
                    &mut captured,
                )?;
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
