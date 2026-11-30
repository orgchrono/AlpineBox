use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{bail, Result};
use btv_schema::DeviceConfig;
use clap::Subcommand;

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
    /// Executa ciclo visual pelos estados [[led_states]] com readback em debugfs
    TestCycle {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        delay: f32,
    },
    /// Calibrador interativo deterministico em 4 fases (poda pinmux + Tri-State high/low/hiz)
    Calibrate {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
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
        LedsAction::TestCycle { host, delay } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let clamped = delay.clamp(0.2, 10.0);
            let inner = format!("/usr/bin/python3 /usr/local/bin/btv-led-ctl --test-cycle {clamped:.1}");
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
        LedsAction::Calibrate { host, all_free } => {
            let ip = pick_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let extra = if all_free { " --all-free" } else { "" };
            let cmd = if ctx.config.device.user == "root" {
                format!("/usr/bin/python3 -u /usr/local/bin/btv-led-ctl --calibrate{extra}")
            } else {
                format!("sudo /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --calibrate{extra}")
            };
            run_interactive_ssh(&ip, &ctx.config.device, Some(&cmd))?;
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
