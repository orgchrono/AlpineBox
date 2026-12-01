use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use schemars::schema_for;
use serde::{Deserialize, Serialize};

use crate::board::{BoardSpec, LedSemanticsSpec, XorgDriver};
use crate::config::{LedBehaviorPreset, SourcesManifest, UserConfig};
use crate::profile::{HubLink, OpenRcSpec, PackageList, ProfileSpec};
use crate::SchemaError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedPlan {
    pub board: BoardSpec,
    pub config: UserConfig,
    #[serde(default)]
    pub effective_led_semantics: LedSemanticsSpec,
    pub xorg_driver: XorgDriver,
    pub zram_mb: u32,
    pub zram_algo: String,
    pub swappiness: u32,
    pub packages: PackageList,
    pub openrc: OpenRcSpec,
    pub hub_links: Vec<HubLink>,
}

fn push_unique(dst: &mut Vec<String>, seen: &mut HashSet<String>, items: &[String]) {
    for item in items {
        if seen.insert(item.clone()) {
            dst.push(item.clone());
        }
    }
}

impl ResolvedPlan {
    pub fn resolve(config: &UserConfig, board: &BoardSpec, profiles: &[ProfileSpec]) -> Self {
        let mut packages = PackageList::default();
        let mut seen_alp_req = HashSet::new();
        let mut seen_alp_opt = HashSet::new();
        let mut seen_deb_req = HashSet::new();
        let mut seen_deb_opt = HashSet::new();

        let mut openrc = OpenRcSpec::default();
        let mut seen_sysinit = HashSet::new();
        let mut seen_boot = HashSet::new();
        let mut seen_default = HashSet::new();

        let mut hub_links = Vec::new();
        let mut seen_links = HashSet::new();

        for p in profiles {
            push_unique(&mut packages.alpine_required, &mut seen_alp_req, &p.packages.alpine_required);
            push_unique(&mut packages.alpine_optional, &mut seen_alp_opt, &p.packages.alpine_optional);
            push_unique(&mut packages.debian_required, &mut seen_deb_req, &p.packages.debian_required);
            push_unique(&mut packages.debian_optional, &mut seen_deb_opt, &p.packages.debian_optional);

            push_unique(&mut openrc.sysinit, &mut seen_sysinit, &p.openrc.sysinit);
            push_unique(&mut openrc.boot, &mut seen_boot, &p.openrc.boot);
            push_unique(&mut openrc.default, &mut seen_default, &p.openrc.default);

            for lnk in &p.hub_links {
                if seen_links.insert((lnk.name.clone(), lnk.port)) {
                    hub_links.push(lnk.clone());
                }
            }
        }

        packages.alpine_optional.retain(|p| !seen_alp_req.contains(p));
        packages.debian_optional.retain(|p| !seen_deb_req.contains(p));

        let effective_led_semantics = config.leds.resolve_semantics(&board.led_semantics);

        Self {
            board: board.clone(),
            config: config.clone(),
            effective_led_semantics,
            xorg_driver: config.desktop.xorg_driver.unwrap_or(board.boot.xorg_driver),
            zram_mb: config.memory.zram_mb.unwrap_or(board.memory.default_zram_mb),
            zram_algo: config
                .memory
                .zram_algo
                .clone()
                .unwrap_or_else(|| board.memory.zram_algo.clone()),
            swappiness: config.memory.swappiness.unwrap_or(board.memory.swappiness),
            packages,
            openrc,
            hub_links,
        }
    }

    pub fn render_runtime_env(&self) -> String {
        let mut links_str = String::new();
        for (idx, l) in self.hub_links.iter().enumerate() {
            if idx > 0 {
                links_str.push(';');
            }
            let _ = write!(links_str, "{}|{}|{}", l.name, l.port, l.path);
        }

        let power_codes: Vec<String> = self
            .board
            .ir
            .power_scancodes
            .iter()
            .map(|c| format!("0x{c:x}"))
            .collect();

        let mut mods = self.board.wifi.blacklist_modules.clone();
        if self.board.wifi.blacklist_cpufreq && !mods.iter().any(|m| m == "cpufreq_dt") {
            mods.push("cpufreq_dt".to_string());
        }

        format!(
            "# Gerado automaticamente pelo btv-schema (SSOT)\n\
BTV_BOARD_ID=\"{}\"\n\
BTV_HOSTNAME=\"{}\"\n\
BTV_USER=\"{}\"\n\
BTV_LOCALE=\"{}\"\n\
BTV_KEYMAP_CONSOLE=\"{}\"\n\
BTV_KEYMAP_X11=\"{}\"\n\
BTV_THEME=\"{}\"\n\
BTV_BROWSER=\"{}\"\n\
BTV_XORG_DRIVER=\"{}\"\n\
BTV_AUDIO_OUTPUT=\"{}\"\n\
BTV_WEB_HUB_PORT=\"{}\"\n\
BTV_WEB_HUB_LINKS=\"{}\"\n\
BTV_ZRAM_SIZE_MB=\"{}\"\n\
BTV_ZRAM_ALGO=\"{}\"\n\
BTV_SWAPPINESS=\"{}\"\n\
BTV_BLACKLIST_MODULES=\"{}\"\n\
BTV_SARADC_THRESHOLD=\"{}\"\n\
BTV_MASKROM_HOLD_SEC=\"{}\"\n\
BTV_ALLOW_DESTRUCTIVE_MASKROM=\"{}\"\n\
BTV_POWER_SCANCODES=\"{}\"\n\
BTV_IR_POWER_ACTION=\"{}\"\n\
BTV_POWER_TRIPLE_TAP_WINDOW_MS=\"{}\"\n",
            self.board.id,
            self.config.device.hostname,
            self.config.device.user,
            self.config.desktop.locale,
            self.config.desktop.keymap_console,
            self.config.desktop.keymap_x11,
            self.config.desktop.theme,
            self.config.desktop.browser,
            self.xorg_driver.as_str(),
            self.config.desktop.audio_output.as_str(),
            self.config.desktop.web_hub_port,
            links_str,
            self.zram_mb,
            self.zram_algo,
            self.swappiness,
            mods.join(" "),
            self.board.buttons.saradc_threshold,
            self.board.buttons.maskrom_hold_sec,
            if self.board.buttons.allow_destructive_maskrom { "1" } else { "0" },
            power_codes.join(","),
            self.config.power.button_action.as_str(),
            self.config.power.triple_tap_window_ms,
        )
    }

    pub fn render_leds_conf(&self) -> String {
        let protected: Vec<String> = self
            .board
            .protected_gpios
            .iter()
            .map(|g| format!("{}:{}", g.chip, g.line))
            .collect();

        let mut out = format!(
            "[global]\npreset = {}\npower_mode = {}\nnet_mode = {}\nintensity_pct = {}\neffect = {}\neffect_speed = {}\n",
            self.config.leds.preset.as_str(),
            self.config.leds.power_mode.as_str(),
            self.config.leds.net_mode.as_str(),
            self.config.leds.intensity_pct,
            self.config.leds.effect.as_str(),
            self.config.leds.effect_speed.as_str(),
        );
        if let Some(standby_pct) = self.config.leds.effective_standby_intensity_pct() {
            let _ = writeln!(out, "standby_intensity_pct = {standby_pct}");
        }
        let _ = write!(out, "\n[protected]\npins = {}\n", protected.join(","));

        for led in &self.board.leds {
            let _ = write!(
                out,
                "\n[led.{}]\nlabel = {}\nchip = {}\nline = {}\nactive_low = {}\ndefault_trigger = {}\nwindow = {}\nchannel = {}\noff_state = {}\n",
                led.role.as_str(),
                led.label,
                led.chip,
                led.line,
                led.active_low,
                led.default_trigger,
                led.effective_window().as_str(),
                led.effective_channel(),
                led.effective_off_state().as_str(),
            );
            if let Some(duty) = led.default_duty {
                let _ = writeln!(out, "default_duty = {duty}");
            }
            if let Some(duty) = led.standby_duty {
                let _ = writeln!(out, "standby_duty = {duty}");
            }
        }

        for preset in &self.board.led_states {
            let pins_spec: Vec<String> = preset
                .pins
                .iter()
                .map(|p| match p.duty {
                    Some(duty) => format!("{}:{}={}@{}", p.chip, p.line, p.state.as_str(), duty),
                    None => format!("{}:{}={}", p.chip, p.line, p.state.as_str()),
                })
                .collect();
            let color = if preset.color.is_empty() {
                preset.name.as_str()
            } else {
                preset.color.as_str()
            };
            let _ = write!(
                out,
                "\n[state.{}]\ngroup = {}\ncolor = {}\npins = {}\n",
                preset.name,
                preset.group.as_str(),
                color,
                pins_spec.join(",")
            );
        }

        out.push_str("\n[semantics]\n");
        for (role, target) in self.effective_led_semantics.entries() {
            let _ = writeln!(out, "{role} = {target}");
        }

        for preset in LedBehaviorPreset::ALL {
            let _ = writeln!(out, "\n[preset.{}]", preset.as_str());
            let _ = writeln!(out, "description = {}", preset.description());
            if let Some(intensity) = preset.suggested_intensity_pct() {
                let _ = writeln!(out, "intensity_pct = {intensity}");
            }
            if let Some(standby_intensity) = preset.suggested_standby_intensity_pct() {
                let _ = writeln!(out, "standby_intensity_pct = {standby_intensity}");
            }
            let resolved = preset.apply_to(&self.board.led_semantics);
            for (role, target) in resolved.entries() {
                let _ = writeln!(out, "{role} = {target}");
            }
        }
        out
    }

    pub fn render_leds_dts_overlay(&self) -> String {
        let mut out = String::from(
            "/dts-v1/;\n/plugin/;\n\n/ {\n\tfragment@0 {\n\t\ttarget-path = \"/\";\n\t\t__overlay__ {\n\t\t\tbtv-leds {\n\t\t\t\tcompatible = \"gpio-leds\";\n\t\t\t\tstatus = \"okay\";\n",
        );

        for led in &self.board.leds {
            let bank = led.chip.trim_start_matches("gpiochip");
            let flag = if led.active_low { 1 } else { 0 };
            let node_name = led.role.as_str().replace('_', "-");
            let _ = write!(
                out,
                "\n\t\t\t\t{} {{\n\t\t\t\t\tlabel = \"{}\";\n\t\t\t\t\tgpios = <&gpio{} {} {}>;\n\t\t\t\t\tlinux,default-trigger = \"none\";\n\t\t\t\t\tdefault-state = \"off\";\n\t\t\t\t}};\n",
                node_name, led.label, bank, led.line, flag
            );
        }

        out.push_str("\t\t\t};\n\t\t};\n\t};\n};\n");
        out
    }

    pub fn render_asound_conf(&self) -> String {
        let card = self.config.desktop.audio_output.alsa_card();
        format!(
            "# Gerado automaticamente pelo AlpineBox btv-schema (SSOT)\n\
pcm.btv_softvol {{\n\
    type softvol\n\
    slave.pcm \"plughw:CARD={card},DEV=0\"\n\
    control {{\n\
        name \"Master\"\n\
        card {card}\n\
    }}\n\
    min_dB -40.0\n\
    max_dB 0.0\n\
}}\n\
pcm.!default {{\n\
    type plug\n\
    slave.pcm \"btv_softvol\"\n\
}}\n\
ctl.!default {{\n\
    type hw\n\
    card {card}\n\
}}\n"
        )
    }

    pub fn render_sysctl_conf(&self) -> String {
        format!(
            "vm.swappiness={}\nvm.page-cluster=0\nvm.vfs_cache_pressure=100\nvm.dirty_background_ratio=3\nvm.dirty_ratio=8\nvm.min_free_kbytes=16384\nvm.oom_kill_allocating_task=0\n",
            self.swappiness
        )
    }

    pub fn render_modprobe_blacklist(&self) -> String {
        let mut mods = self.board.wifi.blacklist_modules.clone();
        if self.board.wifi.blacklist_cpufreq && !mods.iter().any(|m| m == "cpufreq_dt") {
            mods.push("cpufreq_dt".to_string());
        }
        let mut out = String::new();
        for m in &mods {
            let _ = writeln!(out, "blacklist {m}");
        }
        for m in &mods {
            let _ = writeln!(out, "install {m} /bin/true");
        }
        out
    }

    pub fn render_extlinux_conf(&self, root_uuid: &str, boot_uuid: Option<&str>) -> String {
        let mut extra_uuids = String::new();
        if let Some(b_uuid) = boot_uuid {
            let _ = write!(
                extra_uuids,
                " PMOS_FORCE_PARTITION_RESIZE pmos_boot_uuid={b_uuid} pmos_root_uuid={root_uuid}"
            );
        }
        let cmdline = format!(
            "net.ifnames=0 biosdevname=0 earlycon={} console={} console=tty1 root=UUID={} rootfstype=ext4 rootwait rw init=/sbin/init {} cma={}M fbcon=map:0 loglevel=4{}",
            self.board.boot.uart_earlycon,
            self.board.boot.uart_console,
            root_uuid,
            self.board.boot.hdmi_mode,
            self.board.boot.cma_mb,
            extra_uuids
        );
        format!(
            concat!(
                "MENU TITLE AlpineBox / LinuxTV Boot Menu\n",
                "PROMPT 1\n",
                "TIMEOUT 50\n",
                "DEFAULT AlpineBox_Desktop\n\n",
                "LABEL AlpineBox_Desktop\n",
                "\tMENU LABEL AlpineBox Desktop (E16 + Hub)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} btv.mode=desktop\n\n",
                "LABEL LinuxTV_Kodi\n",
                "\tMENU LABEL LinuxTV (Kodi GBM + Mali-400)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} btv.mode=linuxtv\n\n",
                "LABEL AlpineBox_Recovery\n",
                "\tMENU LABEL AlpineBox Recovery (Fallback DTB)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} btv.mode=desktop\n",
            ),
            self.board.boot.dtb,
            cmdline,
            self.board.boot.dtb,
            cmdline,
            self.board.boot.fallback_dtb,
            cmdline
        )
    }

    pub fn to_build_plan_json(&self) -> Result<String, SchemaError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

pub fn export_json_schemas(out_dir: &Path) -> Result<Vec<PathBuf>, SchemaError> {
    fs::create_dir_all(out_dir)?;
    let schemas = [
        ("board.schema.json", serde_json::to_string_pretty(&schema_for!(BoardSpec))?),
        ("profile.schema.json", serde_json::to_string_pretty(&schema_for!(ProfileSpec))?),
        ("config.schema.json", serde_json::to_string_pretty(&schema_for!(UserConfig))?),
        ("sources.schema.json", serde_json::to_string_pretty(&schema_for!(SourcesManifest))?),
    ];

    let mut written = Vec::with_capacity(schemas.len());
    for (fname, content) in schemas {
        let path = out_dir.join(fname);
        fs::write(&path, content + "\n")?;
        written.push(path);
    }
    Ok(written)
}
