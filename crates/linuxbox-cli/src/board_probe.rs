use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use linuxbox_schema::load_toml;
use linuxbox_schema::BoardSpec;
use serde::Deserialize;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_remote_python};

#[derive(Debug, Subcommand)]
pub enum BoardAction {
    /// Lista todas as placas suportadas em boards/*.toml
    List,
    /// Coleta hardware info (DT, RAM, storage, ALSA, rede, BT, GPIOs seguros) de uma Box via SSH
    Probe {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone)]
pub struct BoardSummary {
    pub id: String,
    pub soc: String,
    pub ram_mb: u32,
    pub storage: String,
    pub remote: String,
    pub led_count: usize,
    pub protected_count: usize,
}

#[derive(Debug, Deserialize)]
struct ProbeLedPin {
    chip: String,
    line: u32,
    #[serde(default)]
    consumer: String,
}

#[derive(Debug, Deserialize)]
struct ProbeInspectJson {
    #[serde(default)]
    protected: Vec<ProbeLedPin>,
    #[serde(default)]
    free_unclaimed: Vec<serde_json::Value>,
    #[serde(default, alias = "known_led_candidates")]
    known_leds: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct BoardProbeReport {
    model: String,
    compatible: Vec<String>,
    ram_mb: u32,
    blocks: Vec<String>,
    alsa_cards: Vec<String>,
    net_ifaces: Vec<String>,
    bt_adapters: Vec<String>,
    input_devices: Vec<String>,
    led_inspect: Option<ProbeInspectJson>,
}

pub fn list_boards_summary(boards_dir: &Path) -> Result<Vec<BoardSummary>> {
    if !boards_dir.is_dir() {
        bail!("Boards directory not found: '{}'", boards_dir.display());
    }
    let mut rows = Vec::new();
    for entry in fs::read_dir(boards_dir)? {
        let path = entry?.path();
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let spec: BoardSpec = load_toml(&path)
            .with_context(|| format!("Failed to parse board '{}'", path.display()))?;
        rows.push(BoardSummary {
            id: spec.id,
            soc: spec.soc,
            ram_mb: spec.ram_mb,
            storage: format!("{} ({})", spec.storage.kind, spec.storage.overlay),
            remote: spec.ir.remote.unwrap_or_else(|| "-".to_string()),
            led_count: spec.leds.len(),
            protected_count: spec.protected_gpios.len(),
        });
    }
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(rows)
}

fn format_board_scaffold_toml(rep: &BoardProbeReport) -> String {
    let soc = if rep.compatible.iter().any(|c| c.contains("rk3229")) {
        "RK3229"
    } else if rep.compatible.iter().any(|c| c.contains("rk3228")) {
        "RK3228"
    } else {
        "ARMv7-TVBox"
    };
    let mut prot_lines = String::new();
    if let Some(ref insp) = rep.led_inspect {
        for p in &insp.protected {
            let reason = if p.consumer.trim().is_empty() {
                "DT/Hardware protected pin".to_string()
            } else {
                format!("Consumer: {}", p.consumer.trim())
            };
            prot_lines.push_str(&format!(
                "[[protected_gpios]]\nchip = {:?}\nline = {}\nreason = {:?}\n\n",
                p.chip, p.line, reason
            ));
        }
    }
    if prot_lines.is_empty() {
        prot_lines = "# Add [[protected_gpios]] discovered via led-ctl --inspect\n".to_string();
    }
    let desc_compat = rep.compatible.join(", ");
    let name_safe = rep.model.replace('"', "'");
    let d = &linuxbox_schema::DEFAULTS;
    format!(
        "# Starter LinuxBox BoardSpec scaffold probed cleanly via SSH\n\
         # compatible = [{desc_compat}]\n\
         id = \"probed-board\"\n\
         name = \"{name_safe}\"\n\
         soc = \"{soc}\"\n\
         arch = \"armv7\"\n\
         ram_mb = {ram_mb}\n\n\
         [storage]\n\
         kind = \"emmc\"\n\
         overlay = \"emmc\"\n\
         sector_bytes = 512\n\
         lba_idbloader = 64\n\
         lba_uboot_fit = 16384\n\
         lba_trust = 24576\n\
         lba_boot_part = 32768\n\n\
         [boot]\n\
         dtb = \"rk322x-box.dtb\"\n\
         fallback_dtb = \"rk3229-xms6.dtb\"\n\
         boot_mode = \"extlinux\"\n\
         hdmi_mode = \"video=HDMI-A-1:1280x720@60e\"\n\
         cma_mb = {cma_mb}\n\
         xorg_driver = \"fbdev\"\n\
         uart_earlycon = \"uart8250,mmio32,0x11030000\"\n\
         uart_console = \"ttyS2,115200n8\"\n\n\
         [audio]\n\
         sample_rate = {audio_sr}\n\
         channels = {audio_ch}\n\n\
         [wifi]\n\
         chip = \"unknown\"\n\
         blacklist_modules = []\n\
         blacklist_cpufreq = false\n\n\
         [memory]\n\
         default_zram_mb = {zram_mb}\n\
         zram_algo = \"{zram_algo}\"\n\
         swappiness = {swappiness}\n\
         disable_emmc_swap = true\n\n\
         [buttons]\n\
         enabled = false\n\
         saradc_threshold = {saradc_thr}\n\
         short_press_action = \"restart_desktop\"\n\
         long_press_action = \"enter_usb_loader\"\n\
         maskrom_hold_sec = {maskrom_sec}\n\
         allow_destructive_maskrom = false\n\n\
         [ir]\n\
         remote = \"{def_remote}\"\n\
         keymap = \"{def_keymap}\"\n\
         protocol = \"{def_proto}\"\n\n\
         {prot_lines}",
        ram_mb = rep.ram_mb.max(512),
        cma_mb = d.hardware.cma_mb,
        audio_sr = d.hardware.audio_sample_rate,
        audio_ch = d.hardware.audio_channels,
        zram_mb = d.hardware.zram_mb,
        zram_algo = d.hardware.zram_algo,
        swappiness = d.hardware.swappiness,
        saradc_thr = d.hardware.saradc_threshold,
        maskrom_sec = d.hardware.maskrom_hold_sec,
        def_remote = d.defaults.remote,
        def_keymap = d.defaults.keymap_file_fallback,
        def_proto = d.ir.protocol,
    )
}

pub fn handle_board(ctx: &mut AppContext, action: BoardAction) -> Result<()> {
    match action {
        BoardAction::List => {
            let rows = list_boards_summary(&ctx.root.join("boards"))?;
            println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliBoardTableHeader));
            println!("{}", "-".repeat(86));
            for r in rows {
                println!(
                    "{:<18} {:<10} {:>4}MB  {:<18} {:<16} {:>4} {:>5}",
                    r.id, r.soc, r.ram_mb, r.storage, r.remote, r.led_count, r.protected_count
                );
            }
        }
        BoardAction::Probe { host, out } => {
            let ip = match host {
                Some(h) if !h.trim().is_empty() => h.trim().to_string(),
                _ => {
                    if let (Some(found), _) = discover_box_with_options(ctx, None, true)? {
                        found
                    } else {
                        resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
                    }
                }
            };
            let led_ctl_bin = linuxbox_schema::DEFAULTS.paths.led_ctl_bin.as_str();
            let py = format!(
                r#"import glob, json, os, re, subprocess
LED_CTL_BIN = {led_ctl_bin:?}
def read_str(p):
    try:
        return open(p, "rb").read().replace(b"\x00", b"\n").decode("utf-8", errors="ignore").strip()
    except OSError:
        return ""
model = read_str("/proc/device-tree/model").splitlines()[0] if os.path.exists("/proc/device-tree/model") else "unknown"
compat = [s for s in read_str("/proc/device-tree/compatible").splitlines() if s]
ram_mb = 0
if os.path.exists("/proc/meminfo"):
    for ln in open("/proc/meminfo", encoding="utf-8", errors="ignore"):
        if ln.startswith("MemTotal:"):
            kb = int(re.findall(r"\d+", ln)[0])
            ram_mb = max(1, round(kb / 1024))
            break
blocks = []
for b in sorted(glob.glob("/sys/block/*")):
    bn = os.path.basename(b)
    if bn.startswith(("loop", "ram", "zram")):
        continue
    sz = int(open(f"{{b}}/size").read().strip()) if os.path.exists(f"{{b}}/size") else 0
    blocks.append(f"{{bn}}({{round(sz * 512 / (1024**3), 2)}}GiB)")
alsa = []
ap = subprocess.run(["aplay", "-l"], capture_output=True, text=True)
if ap.returncode == 0:
    alsa = [ln.strip() for ln in ap.stdout.splitlines() if ln.strip().startswith("card ")]
nets = [os.path.basename(n) for n in sorted(glob.glob("/sys/class/net/*")) if os.path.basename(n) != "lo"]
bts = [os.path.basename(b) for b in sorted(glob.glob("/sys/class/bluetooth/hci*"))]
inputs = []
for ev in sorted(glob.glob("/dev/input/event*")):
    nf = f"/sys/class/input/{{os.path.basename(ev)}}/device/name"
    nm = open(nf, encoding="utf-8", errors="ignore").read().strip() if os.path.isfile(nf) else ""
    inputs.append(f"{{os.path.basename(ev)}}:{{nm}}")
led_insp = None
if os.path.exists(LED_CTL_BIN):
    lr = subprocess.run(["/usr/bin/python3", LED_CTL_BIN, "--inspect-json"], capture_output=True, text=True)
    if lr.returncode == 0 and lr.stdout.strip().startswith("{{"):
        led_insp = json.loads(lr.stdout)
rep = {{
    "model": model,
    "compatible": compat,
    "ram_mb": ram_mb,
    "blocks": blocks,
    "alsa_cards": alsa,
    "net_ifaces": nets,
    "bt_adapters": bts,
    "input_devices": inputs,
    "led_inspect": led_insp,
}}
print("LINUXBOX_BOARD_PROBE_JSON:" + json.dumps(rep))
"#
            );
            let res = run_remote_python(&ip, &ctx.config.device, &py, true)?;
            if !res.status.success() {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsBoardProbeFailed,
                        &[
                            ("host", &ip),
                            ("stderr", &String::from_utf8_lossy(&res.stderr)),
                        ],
                    )
                );
            }
            let stdout = String::from_utf8_lossy(&res.stdout);
            let json_line = stdout
                .lines()
                .find_map(|l| l.strip_prefix("LINUXBOX_BOARD_PROBE_JSON:"))
                .ok_or_else(|| anyhow::anyhow!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsBoardProbeMissing)))?;
            let rep: BoardProbeReport = serde_json::from_str(json_line)?;

            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliBoardProbeHeader,
                    &[("host", &ip)],
                )
            );
            println!("  Model      : {}", rep.model);
            println!("  Compatible : {}", rep.compatible.join(", "));
            println!("  RAM        : {} MiB", rep.ram_mb);
            println!("  Storage    : {}", rep.blocks.join(", "));
            println!("  Network    : {} | BT: {}", rep.net_ifaces.join(", "), rep.bt_adapters.join(", "));
            println!("  ALSA Cards : {}", rep.alsa_cards.join(" | "));
            println!("  Inputs     : {}", rep.input_devices.join(" | "));
            if let Some(ref insp) = rep.led_inspect {
                println!(
                    "  GPIO Insp  : protected={} | known_leds={} | free_unclaimed={}",
                    insp.protected.len(),
                    insp.known_leds.len(),
                    insp.free_unclaimed.len()
                );
            }
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let scaffold = format_board_scaffold_toml(&rep);
                fs::write(&out_path, scaffold.replace("\r\n", "\n"))?;
                println!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::CliBoardProbeSaved,
                        &[("path", &out_path.display().to_string())],
                    )
                );
            }
        }
    }
    Ok(())
}
