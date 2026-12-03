use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use linuxbox_schema::{load_toml, BoardSpec};
use serde::{Deserialize, Serialize};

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
    /// Ranqueia quais perfis em boards/*.toml correspondem ao hardware da Box via SSH
    Match {
        #[arg(long)]
        host: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DevAction {
    /// Mostra estado do Modo Desenvolvedor, SoC e arquitetura na Box via SSH
    Status {
        #[arg(long)]
        host: Option<String>,
    },
    /// Ativa Modo Desenvolvedor intra-box (e opcionalmente o debug OSD no Kodi)
    Enable {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        kodi_osd: bool,
    },
    /// Desativa Modo Desenvolvedor intra-box
    Disable {
        #[arg(long)]
        host: Option<String>,
    },
    /// Coleta e imprime o relatorio JSON Multi-ARM do hw-probe da Box
    Probe {
        #[arg(long)]
        host: Option<String>,
    },
    /// Exporta o RemoteSpec TOML ativo (com overrides dinamicos do Kodi) via SSH
    ExportRemote {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value = "custom-captured")]
        remote_id: String,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeLedPin {
    #[serde(default)]
    pub chip: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub consumer: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeInspectJson {
    #[serde(default)]
    pub protected: Vec<ProbeLedPin>,
    #[serde(default)]
    pub free_unclaimed: Vec<serde_json::Value>,
    #[serde(default, alias = "known_led_candidates")]
    pub known_leds: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoardProbeReport {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub compatible: Vec<String>,
    #[serde(default)]
    pub uname_arch: String,
    #[serde(default)]
    pub soc_family: String,
    #[serde(default)]
    pub soc: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub gpu_driver: String,
    #[serde(default)]
    pub vpu_driver: String,
    #[serde(default)]
    pub vpu_nodes: Vec<String>,
    #[serde(default)]
    pub wifi_hints: Vec<String>,
    #[serde(default)]
    pub mac_ouis: Vec<String>,
    #[serde(default)]
    pub rc_devices: Vec<serde_json::Value>,
    #[serde(default)]
    pub uart_console: String,
    #[serde(default)]
    pub uart_earlycon: String,
    #[serde(default)]
    pub dtb_guess: String,
    #[serde(default)]
    pub fallback_dtb: String,
    #[serde(default)]
    pub storage_kind: String,
    #[serde(default)]
    pub elogind_power_guard: bool,
    #[serde(default)]
    pub dev_mode: Option<serde_json::Value>,
    #[serde(default)]
    pub ram_mb: u32,
    #[serde(default)]
    pub blocks: Vec<String>,
    #[serde(default)]
    pub alsa_cards: Vec<String>,
    #[serde(default)]
    pub net_ifaces: Vec<String>,
    #[serde(default)]
    pub bt_adapters: Vec<String>,
    #[serde(default)]
    pub input_devices: Vec<String>,
    #[serde(default)]
    pub led_inspect: Option<ProbeInspectJson>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMatch {
    pub id: String,
    pub score: u32,
    pub reasons: Vec<String>,
}

struct ArmPlatformProfile {
    soc_family: &'static str,
    soc: &'static str,
    arch: &'static str,
    xorg_driver: &'static str,
    uart_console: &'static str,
    uart_earlycon: &'static str,
    dtb: &'static str,
    fallback_dtb: &'static str,
    lba_idbloader: u64,
    lba_uboot_fit: u64,
    lba_trust: u64,
    lba_boot_part: u64,
}

fn classify_arm_profile(rep: &BoardProbeReport) -> ArmPlatformProfile {
    let mut joined = rep.compatible.join(" ").to_ascii_lowercase();
    joined.push(' ');
    joined.push_str(&rep.model.to_ascii_lowercase());
    joined.push(' ');
    joined.push_str(&rep.soc.to_ascii_lowercase());
    let ua = format!("{} {}", rep.uname_arch, rep.arch).to_ascii_lowercase();
    let is_64 = ua.contains("aarch64") || ua.contains("arm64");

    for (needle, soc, dtb, early) in [
        ("rk3588", "RK3588", "rk3588-box.dtb", "uart8250,mmio32,0xfeb50000"),
        ("rk3568", "RK3568", "rk3568-box.dtb", "uart8250,mmio32,0xfe660000"),
        ("rk3566", "RK3566", "rk3566-box.dtb", "uart8250,mmio32,0xfe660000"),
        ("rk3399", "RK3399", "rk3399-box.dtb", "uart8250,mmio32,0xff1a0000"),
        ("rk3328", "RK3328", "rk3328-box.dtb", "uart8250,mmio32,0xff130000"),
        ("rk3318", "RK3318", "rk3318-box.dtb", "uart8250,mmio32,0xff130000"),
    ] {
        if joined.contains(needle) {
            return ArmPlatformProfile {
                soc_family: "rockchip",
                soc,
                arch: "aarch64",
                xorg_driver: "modesetting",
                uart_console: "ttyS2,1500000n8",
                uart_earlycon: early,
                dtb,
                fallback_dtb: "rk3328-box.dtb",
                lba_idbloader: 64,
                lba_uboot_fit: 16384,
                lba_trust: 24576,
                lba_boot_part: 32768,
            };
        }
    }

    if joined.contains("rk3229") || joined.contains("rk3228") || joined.contains("rk322x") {
        let soc = if joined.contains("rk3228") && !joined.contains("rk3229") {
            "RK3228"
        } else {
            "RK3229"
        };
        return ArmPlatformProfile {
            soc_family: "rockchip",
            soc,
            arch: "armv7",
            xorg_driver: "fbdev",
            uart_console: "ttyS2,115200n8",
            uart_earlycon: "uart8250,mmio32,0x11030000",
            dtb: "rk322x-box.dtb",
            fallback_dtb: "rk3229-xms6.dtb",
            lba_idbloader: 64,
            lba_uboot_fit: 16384,
            lba_trust: 24576,
            lba_boot_part: 32768,
        };
    }

    for (needle, soc, arch, xorg, dtb, early) in [
        ("h618", "H618", "aarch64", "modesetting", "sun50i-h618-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("h616", "H616", "aarch64", "modesetting", "sun50i-h616-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("h313", "H313", "aarch64", "modesetting", "sun50i-h313-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("sun50i-h6", "H6", "aarch64", "modesetting", "sun50i-h6-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("sun50i-h5", "H5", "aarch64", "modesetting", "sun50i-h5-tvbox.dtb", "uart8250,mmio32,0x01c28000"),
        ("sun8i-h3", "H3", "armv7", "fbdev", "sun8i-h3-tvbox.dtb", "uart8250,mmio32,0x01c28000"),
    ] {
        if joined.contains(needle) {
            return ArmPlatformProfile {
                soc_family: "allwinner",
                soc,
                arch,
                xorg_driver: xorg,
                uart_console: "ttyS0,115200n8",
                uart_earlycon: early,
                dtb,
                fallback_dtb: if arch == "aarch64" { "sun50i-h6-tvbox.dtb" } else { "sun8i-h3-tvbox.dtb" },
                lba_idbloader: 16,
                lba_uboot_fit: 80,
                lba_trust: 24576,
                lba_boot_part: 32768,
            };
        }
    }

    for (needles, soc, dtb) in [
        (&["s905x3", "meson-sm1"][..], "S905X3", "meson-sm1-x96-air.dtb"),
        (&["s905x2", "meson-g12a"][..], "S905X2", "meson-g12a-x96-max.dtb"),
        (&["s922x", "meson-g12b"][..], "S922X", "meson-g12b-gtking.dtb"),
        (&["s905w", ""][..], "S905W", "meson-gxl-s905w-tx3-mini.dtb"),
        (&["s905x", "meson-gxl"][..], "S905X", "meson-gxl-s905x-p212.dtb"),
        (&["s912", "meson-gxm"][..], "S912", "meson-gxm-q200.dtb"),
        (&["s905", "meson-gxbb"][..], "S905", "meson-gxbb-p200.dtb"),
    ] {
        if needles.iter().any(|n| !n.is_empty() && joined.contains(n)) {
            return ArmPlatformProfile {
                soc_family: "amlogic",
                soc,
                arch: "aarch64",
                xorg_driver: "modesetting",
                uart_console: "ttyAML0,115200n8",
                uart_earlycon: "meson,0xff803000",
                dtb,
                fallback_dtb: "meson-gxl-s905w-tx3-mini.dtb",
                lba_idbloader: 1,
                lba_uboot_fit: 1024,
                lba_trust: 8192,
                lba_boot_part: 32768,
            };
        }
    }

    for (needle, soc, dtb) in [
        ("bcm2712", "BCM2712", "bcm2712-rpi-5-b.dtb"),
        ("bcm2711", "BCM2711", "bcm2711-rpi-4-b.dtb"),
        ("bcm2837", "BCM2837", "bcm2837-rpi-3-b.dtb"),
    ] {
        if joined.contains(needle) {
            return ArmPlatformProfile {
                soc_family: "broadcom",
                soc,
                arch: "aarch64",
                xorg_driver: "modesetting",
                uart_console: "ttyAMA0,115200n8",
                uart_earlycon: "pl011,0xfe201000",
                dtb,
                fallback_dtb: dtb,
                lba_idbloader: 2048,
                lba_uboot_fit: 4096,
                lba_trust: 8192,
                lba_boot_part: 32768,
            };
        }
    }

    ArmPlatformProfile {
        soc_family: "arm-generic",
        soc: if is_64 { "ARM64-TVBox" } else { "ARMv7-TVBox" },
        arch: if is_64 { "aarch64" } else { "armv7" },
        xorg_driver: if is_64 { "modesetting" } else { "fbdev" },
        uart_console: "ttyS0,115200n8",
        uart_earlycon: "uart8250,mmio32,0x11030000",
        dtb: "board.dtb",
        fallback_dtb: "board-fallback.dtb",
        lba_idbloader: 64,
        lba_uboot_fit: 16384,
        lba_trust: 24576,
        lba_boot_part: 32768,
    }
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

pub fn match_boards_against_probe(boards_dir: &Path, rep: &BoardProbeReport) -> Result<Vec<BoardMatch>> {
    if !boards_dir.is_dir() {
        bail!("Boards directory not found: '{}'", boards_dir.display());
    }
    let plat = classify_arm_profile(rep);
    let probed_soc = if !rep.soc.trim().is_empty() {
        rep.soc.trim().to_string()
    } else {
        plat.soc.to_string()
    };
    let probed_arch = if !rep.arch.trim().is_empty() {
        rep.arch.trim().to_string()
    } else {
        plat.arch.to_string()
    };
    let probed_storage = if !rep.storage_kind.trim().is_empty() {
        rep.storage_kind.trim().to_ascii_lowercase()
    } else if rep.blocks.iter().any(|b| b.contains("emmc") || b.contains("mmcblk2") || b.contains("mmcblk1")) {
        "emmc".to_string()
    } else {
        "sd".to_string()
    };
    let compat_lower = format!("{} {}", rep.compatible.join(" "), rep.model).to_ascii_lowercase();
    let probed_ouis: BTreeSet<String> = rep.mac_ouis.iter().map(|s| s.trim().to_ascii_lowercase()).collect();

    let mut out = Vec::new();
    for entry in fs::read_dir(boards_dir)? {
        let path = entry?.path();
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let spec: BoardSpec = load_toml(&path)?;
        let mut raw_score: u32 = 0;
        let mut reasons = Vec::new();

        if spec
            .mac_oui
            .iter()
            .any(|o| probed_ouis.contains(&o.trim().to_ascii_lowercase()))
        {
            raw_score += 45;
            reasons.push("mac_oui".to_string());
        }
        if spec.soc.eq_ignore_ascii_case(&probed_soc) {
            raw_score += 30;
            reasons.push(format!("soc={}", spec.soc));
        } else {
            let s_up = spec.soc.to_ascii_uppercase();
            let p_up = probed_soc.to_ascii_uppercase();
            let same_sub = (s_up.starts_with("RK322") && p_up.starts_with("RK322"))
                || (s_up.starts_with("H6") && p_up.starts_with("H6"))
                || (s_up.starts_with("S905") && p_up.starts_with("S905"));
            if same_sub {
                raw_score += 12;
                reasons.push(format!("soc_family~{}", spec.soc));
            }
        }
        if spec
            .dtb_hints
            .iter()
            .any(|h| !h.trim().is_empty() && compat_lower.contains(&h.trim().to_ascii_lowercase()))
        {
            raw_score += 20;
            reasons.push("dtb_hint".to_string());
        }
        if spec.arch.eq_ignore_ascii_case(&probed_arch) {
            raw_score += 15;
            reasons.push(format!("arch={}", spec.arch));
        }
        if rep.ram_mb > 0 && spec.ram_mb.abs_diff(rep.ram_mb) <= 256 {
            raw_score += 5;
            reasons.push(format!("ram={}MB", spec.ram_mb));
        }
        let wifi_chip = spec.wifi.chip.trim().to_ascii_lowercase();
        if !wifi_chip.is_empty()
            && wifi_chip != "unknown"
            && wifi_chip != "generic-sdio"
            && rep
                .wifi_hints
                .iter()
                .any(|w| w.trim().eq_ignore_ascii_case(&wifi_chip))
        {
            raw_score += 15;
            reasons.push(format!("wifi={}", spec.wifi.chip));
        }
        if spec.storage.kind.eq_ignore_ascii_case(&probed_storage) {
            raw_score += 5;
            reasons.push(format!("storage={}", spec.storage.kind));
        }
        if reasons.is_empty() {
            reasons.push("none".to_string());
        }
        out.push(BoardMatch {
            id: spec.id,
            score: raw_score.min(100),
            reasons,
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

pub fn format_board_scaffold_toml(rep: &BoardProbeReport) -> String {
    let plat = classify_arm_profile(rep);
    let soc = if !rep.soc.trim().is_empty() { rep.soc.trim() } else { plat.soc };
    let arch = if !rep.arch.trim().is_empty() { rep.arch.trim() } else { plat.arch };
    let ram_mb = rep.ram_mb.max(512);
    let max_cma = (ram_mb / 4).max(16);
    let d = &linuxbox_schema::DEFAULTS;
    let cma_target = if arch == "aarch64" && ram_mb >= 1536 { 256 } else { d.hardware.cma_mb };
    let cma_mb = cma_target.min(max_cma);
    let zram_target = if ram_mb >= 1536 { 512 } else { d.hardware.zram_mb };
    let zram_mb = zram_target.min((ram_mb * 75) / 100);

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
    let name_safe = if rep.model.trim().is_empty() {
        format!("Probed {soc} Board")
    } else {
        rep.model.replace('"', "'")
    };
    let slug = format!("probed-{}", soc.to_ascii_lowercase().replace(' ', "-"));
    let storage_kind = if rep.storage_kind.trim().is_empty() { "emmc" } else { rep.storage_kind.trim() };
    let overlay_kind = if storage_kind == "emmc" { "emmc" } else { "sd" };
    let wifi_chip = rep.wifi_hints.first().map(String::as_str).unwrap_or("generic-sdio");
    let ouis_json = serde_json::to_string(&rep.mac_ouis).unwrap_or_else(|_| "[]".to_string());
    let hints_json = serde_json::to_string(&[soc.to_ascii_lowercase(), plat.soc_family.to_string()])
        .unwrap_or_else(|_| "[]".to_string());
    let dtb = if rep.dtb_guess.trim().is_empty() { plat.dtb } else { rep.dtb_guess.trim() };
    let fallback_dtb = if rep.fallback_dtb.trim().is_empty() { plat.fallback_dtb } else { rep.fallback_dtb.trim() };
    let uart_con = if rep.uart_console.trim().is_empty() { plat.uart_console } else { rep.uart_console.trim() };
    let uart_early = if rep.uart_earlycon.trim().is_empty() { plat.uart_earlycon } else { rep.uart_earlycon.trim() };
    let def_remote = if arch == "aarch64" { "generic-android-tvbox" } else { d.defaults.remote.as_str() };

    format!(
        "# Starter LinuxBox BoardSpec scaffold probed cleanly via SSH\n\
         # compatible = [{desc_compat}]\n\
         id = \"{slug}\"\n\
         name = \"{name_safe}\"\n\
         soc = \"{soc}\"\n\
         arch = \"{arch}\"\n\
         ram_mb = {ram_mb}\n\
         mac_oui = {ouis_json}\n\
         dtb_hints = {hints_json}\n\
         led_profile_name = \"\"\n\n\
         [storage]\n\
         kind = \"{storage_kind}\"\n\
         overlay = \"{overlay_kind}\"\n\
         sector_bytes = 512\n\
         lba_idbloader = {lba_idl}\n\
         lba_uboot_fit = {lba_ub}\n\
         lba_trust = {lba_tr}\n\
         lba_boot_part = {lba_bp}\n\n\
         [boot]\n\
         dtb = \"{dtb}\"\n\
         fallback_dtb = \"{fallback_dtb}\"\n\
         boot_mode = \"extlinux\"\n\
         hdmi_mode = \"video=HDMI-A-1:1280x720@60e\"\n\
         cma_mb = {cma_mb}\n\
         xorg_driver = \"{xorg_drv}\"\n\
         uart_earlycon = \"{uart_early}\"\n\
         uart_console = \"{uart_con}\"\n\n\
         [audio]\n\
         sample_rate = {audio_sr}\n\
         channels = {audio_ch}\n\n\
         [wifi]\n\
         chip = \"{wifi_chip}\"\n\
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
        lba_idl = plat.lba_idbloader,
        lba_ub = plat.lba_uboot_fit,
        lba_tr = plat.lba_trust,
        lba_bp = plat.lba_boot_part,
        xorg_drv = plat.xorg_driver,
        audio_sr = d.hardware.audio_sample_rate,
        audio_ch = d.hardware.audio_channels,
        zram_algo = d.hardware.zram_algo,
        swappiness = d.hardware.swappiness,
        saradc_thr = d.hardware.saradc_threshold,
        maskrom_sec = d.hardware.maskrom_hold_sec,
        def_keymap = d.defaults.keymap_file_fallback,
        def_proto = d.ir.protocol,
    )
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

fn probe_host_report(ctx: &mut AppContext, ip: &str) -> Result<BoardProbeReport> {
    let led_ctl_bin = linuxbox_schema::DEFAULTS.paths.led_ctl_bin.as_str();
    let hw_probe_bin = linuxbox_schema::DEFAULTS.paths.hw_probe_bin.as_str();
    let py = format!(
        r#"import glob, json, os, platform, re, subprocess
HW_PROBE_BIN = {hw_probe_bin:?}
LED_CTL_BIN = {led_ctl_bin:?}
if os.path.isfile(HW_PROBE_BIN):
    hw = subprocess.run(["/usr/bin/python3", HW_PROBE_BIN, "--json"], capture_output=True, text=True)
    if hw.returncode == 0 and hw.stdout.strip().startswith("{{"):
        print("LINUXBOX_BOARD_PROBE_JSON:" + hw.stdout.strip())
        raise SystemExit(0)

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
storage_kind = "emmc"
has_mmc = False
has_sd = False
for b in sorted(glob.glob("/sys/block/*")):
    bn = os.path.basename(b)
    if bn.startswith(("loop", "ram", "zram")):
        continue
    sz = int(open(f"{{b}}/size").read().strip()) if os.path.exists(f"{{b}}/size") else 0
    dt_f = f"{{b}}/device/type"
    if os.path.isfile(dt_f):
        tv = open(dt_f, encoding="utf-8", errors="ignore").read().strip().upper()
        if tv == "MMC":
            has_mmc = True
        elif tv == "SD":
            has_sd = True
    blocks.append(f"{{bn}}({{round(sz * 512 / (1024**3), 2)}}GiB)")
if not has_mmc and has_sd:
    storage_kind = "sd"
alsa = []
ap = subprocess.run(["aplay", "-l"], capture_output=True, text=True)
if ap.returncode == 0:
    alsa = [ln.strip() for ln in ap.stdout.splitlines() if ln.strip().startswith("card ")]
nets = []
mac_ouis = []
for n in sorted(glob.glob("/sys/class/net/*")):
    bn = os.path.basename(n)
    if bn == "lo":
        continue
    nets.append(bn)
    af = f"{{n}}/address"
    if os.path.isfile(af):
        mac = open(af, encoding="utf-8", errors="ignore").read().strip().lower()
        pts = mac.split(":")
        if len(pts) == 6 and not mac.startswith("00:00:00"):
            oui = ":".join(pts[:3])
            if oui not in mac_ouis:
                mac_ouis.append(oui)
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
    "uname_arch": platform.machine(),
    "storage_kind": storage_kind,
    "mac_ouis": mac_ouis,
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
    let res = run_remote_python(ip, &ctx.config.device, &py, true)?;
    if !res.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsBoardProbeFailed,
                &[
                    ("host", ip),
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
    Ok(serde_json::from_str(json_line)?)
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
            let ip = pick_host(ctx, host.as_deref())?;
            let rep = probe_host_report(ctx, &ip)?;

            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliBoardProbeHeader,
                    &[("host", &ip)],
                )
            );
            println!("  Model      : {}", rep.model);
            if !rep.soc.is_empty() {
                println!("  SoC/Arch   : {} ({}) | {} ({})", rep.soc, rep.soc_family, rep.arch, rep.uname_arch);
            }
            println!("  Compatible : {}", rep.compatible.join(", "));
            println!("  RAM        : {} MiB", rep.ram_mb);
            println!("  Storage    : {}", rep.blocks.join(", "));
            println!("  Network    : {} | OUIs: {} | BT: {}", rep.net_ifaces.join(", "), rep.mac_ouis.join(", "), rep.bt_adapters.join(", "));
            if !rep.wifi_hints.is_empty() {
                println!("  Wi-Fi/SDIO : {}", rep.wifi_hints.join(", "));
            }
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
            if let Ok(matches) = match_boards_against_probe(&ctx.root.join("boards"), &rep) {
                for m in matches.into_iter().take(3) {
                    let id_pad = format!("{:<20}", m.id);
                    let score_pad = format!("{:>3}", m.score);
                    println!(
                        "{}",
                        linuxbox_i18n::tf(
                            linuxbox_i18n::MsgKey::CliBoardMatchLine,
                            &[
                                ("id", &id_pad),
                                ("score", &score_pad),
                                ("reasons", &m.reasons.join(", ")),
                            ],
                        )
                    );
                }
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
        BoardAction::Match { host } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let rep = probe_host_report(ctx, &ip)?;
            let matches = match_boards_against_probe(&ctx.root.join("boards"), &rep)?;
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliBoardProbeHeader,
                    &[("host", &ip)],
                )
            );
            for m in matches {
                let id_pad = format!("{:<20}", m.id);
                let score_pad = format!("{:>3}", m.score);
                println!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::CliBoardMatchLine,
                        &[
                            ("id", &id_pad),
                            ("score", &score_pad),
                            ("reasons", &m.reasons.join(", ")),
                        ],
                    )
                );
            }
        }
    }
    Ok(())
}

pub fn handle_dev(ctx: &mut AppContext, action: DevAction) -> Result<()> {
    let hw_probe_bin = linuxbox_schema::DEFAULTS.paths.hw_probe_bin.as_str();
    match action {
        DevAction::Status { host } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let rep = probe_host_report(ctx, &ip)?;
            let enabled = rep
                .dev_mode
                .as_ref()
                .and_then(|v| v.get("enabled"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let plat = classify_arm_profile(&rep);
            let soc = if rep.soc.is_empty() { plat.soc } else { rep.soc.as_str() };
            let arch = if rep.arch.is_empty() { plat.arch } else { rep.arch.as_str() };
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevStatusLine,
                    &[
                        ("host", &ip),
                        ("enabled", &enabled.to_string()),
                        ("soc", soc),
                        ("arch", arch),
                    ],
                )
            );
        }
        DevAction::Enable { host, kodi_osd } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let patch = serde_json::json!({
                "enabled": true,
                "kodi_debug_osd": kodi_osd,
            })
            .to_string();
            let py = format!(
                r#"import subprocess, sys
res = subprocess.run(["/usr/bin/python3", {hw_probe_bin:?}, "--dev-set", {patch:?}], capture_output=True, text=True)
sys.stdout.write(res.stdout)
sys.stderr.write(res.stderr)
sys.exit(res.returncode)
"#
            );
            let res = run_remote_python(&ip, &ctx.config.device, &py, true)?;
            if !res.status.success() {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsDevCmdFailed,
                        &[("host", &ip), ("stderr", &String::from_utf8_lossy(&res.stderr))],
                    )
                );
            }
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevToggled,
                    &[("host", &ip), ("state", "enabled")],
                )
            );
        }
        DevAction::Disable { host } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let py = format!(
                r#"import subprocess, sys
res = subprocess.run(["/usr/bin/python3", {hw_probe_bin:?}, "--dev-disable"], capture_output=True, text=True)
sys.stdout.write(res.stdout)
sys.stderr.write(res.stderr)
sys.exit(res.returncode)
"#
            );
            let res = run_remote_python(&ip, &ctx.config.device, &py, true)?;
            if !res.status.success() {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsDevCmdFailed,
                        &[("host", &ip), ("stderr", &String::from_utf8_lossy(&res.stderr))],
                    )
                );
            }
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevToggled,
                    &[("host", &ip), ("state", "disabled")],
                )
            );
        }
        DevAction::Probe { host } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let rep = probe_host_report(ctx, &ip)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        DevAction::ExportRemote { host, remote_id, out } => {
            let ip = pick_host(ctx, host.as_deref())?;
            let py = format!(
                r#"import importlib.machinery, importlib.util
loader = importlib.machinery.SourceFileLoader("linuxbox_hw_probe", {hw_probe_bin:?})
spec = importlib.util.spec_from_loader("linuxbox_hw_probe", loader)
mod = importlib.util.module_from_spec(spec)
loader.exec_module(mod)
print(mod.export_merged_remote_toml(remote_id={remote_id:?}), end="")
"#
            );
            let res = run_remote_python(&ip, &ctx.config.device, &py, true)?;
            if !res.status.success() {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsDevCmdFailed,
                        &[("host", &ip), ("stderr", &String::from_utf8_lossy(&res.stderr))],
                    )
                );
            }
            let toml_txt = String::from_utf8_lossy(&res.stdout).replace("\r\n", "\n");
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&out_path, &toml_txt)?;
                println!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::CliIrCaptureSaved,
                        &[("path", &out_path.display().to_string())],
                    )
                );
            } else {
                print!("{toml_txt}");
            }
        }
    }
    Ok(())
}
