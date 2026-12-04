use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use schemars::schema_for;
use serde::{Deserialize, Serialize};

use crate::board::{BoardSpec, LedSemanticsSpec, XorgDriver};
use crate::config::{LedBehaviorPreset, SourcesManifest, UserConfig};
use crate::edition::EditionSpec;
use crate::profile::{HubLink, OpenRcSpec, PackageList, ProfileSpec};
use crate::remote::RemoteSpec;
use crate::SchemaError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedPlan {
    pub board: BoardSpec,
    pub config: UserConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<EditionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteSpec>,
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
        Self::resolve_with_ssot(config, board, profiles, None, None)
    }

    pub fn resolve_with_ssot(
        config: &UserConfig,
        board: &BoardSpec,
        profiles: &[ProfileSpec],
        edition: Option<EditionSpec>,
        remote: Option<RemoteSpec>,
    ) -> Self {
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
            push_unique(
                &mut packages.alpine_required,
                &mut seen_alp_req,
                &p.packages.alpine_required,
            );
            push_unique(
                &mut packages.alpine_optional,
                &mut seen_alp_opt,
                &p.packages.alpine_optional,
            );
            push_unique(
                &mut packages.debian_required,
                &mut seen_deb_req,
                &p.packages.debian_required,
            );
            push_unique(
                &mut packages.debian_optional,
                &mut seen_deb_opt,
                &p.packages.debian_optional,
            );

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
            edition,
            remote,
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

    pub fn effective_edition_id(&self) -> &str {
        if let Some(ref ed) = self.edition {
            return &ed.id;
        }
        if !self.config.edition.trim().is_empty() {
            return &self.config.edition;
        }
        "fusion"
    }

    pub fn effective_default_mode(&self) -> &str {
        if let Some(ref ed) = self.edition {
            return match ed.default_mode.as_str() {
                "pcbox" => "pcbox",
                "headless" => "headless",
                "libreelec" => "libreelec",
                _ => "linuxtv",
            };
        }
        if self.config.profiles.iter().any(|p| p == "linuxtv") {
            "linuxtv"
        } else {
            "pcbox"
        }
    }

    pub fn effective_remote_id(&self) -> String {
        self.remote
            .as_ref()
            .map(|r| r.id.clone())
            .or_else(|| self.config.remote.clone())
            .or_else(|| self.board.ir.remote.clone())
            .unwrap_or_else(|| crate::defaults::DEFAULTS.defaults.remote.clone())
    }

    pub fn effective_kernel_modules(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if !self.board.boot.kernel_modules.is_empty() {
            push_unique(&mut out, &mut seen, &self.board.boot.kernel_modules);
            return out;
        }
        let soc = self.board.soc.trim().to_ascii_uppercase();
        let defaults: &[&str] = if soc.starts_with("RK322") {
            &[
                "phy_rockchip_inno_hdmi",
                "dw_hdmi",
                "dw_hdmi_rockchip",
                "rockchipdrm",
                "lima",
                "rockchip_rga",
                "rockchip_vdec",
                "hantro_vpu",
                "cpufreq-dt",
                "rockchip_ir",
                "ir_nec_decoder",
                "rockchip_saradc",
                "industrialio",
                "uinput",
            ]
        } else if soc.starts_with("RK33") || soc.starts_with("RK35") {
            &[
                "dw_hdmi",
                "dw_hdmi_rockchip",
                "rockchipdrm",
                "lima",
                "panfrost",
                "hantro_vpu",
                "rkvdec",
                "cpufreq-dt",
                "ir_nec_decoder",
                "uinput",
            ]
        } else if soc.starts_with("S905")
            || soc.starts_with("S922")
            || soc.starts_with("A311")
            || soc.contains("MESON")
        {
            &[
                "meson_drm",
                "meson_dw_hdmi",
                "lima",
                "panfrost",
                "meson_ir",
                "ir_nec_decoder",
                "cpufreq-dt",
                "uinput",
            ]
        } else if soc.starts_with("H6")
            || soc.starts_with("H313")
            || soc.starts_with("H3")
            || soc.starts_with("A64")
            || soc.contains("SUN")
        {
            &[
                "sun4i_drm",
                "sun8i_dw_hdmi",
                "panfrost",
                "lima",
                "sunxi_cedrus",
                "sunxi_cir",
                "ir_nec_decoder",
                "cpufreq-dt",
                "uinput",
            ]
        } else {
            &["drm_kms_helper", "cpufreq-dt", "ir_nec_decoder", "uinput"]
        };
        let owned: Vec<String> = defaults.iter().map(|s| (*s).to_string()).collect();
        push_unique(&mut out, &mut seen, &owned);
        out
    }

    pub fn effective_ir_modules(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if !self.board.ir.driver_modules.is_empty() {
            push_unique(&mut out, &mut seen, &self.board.ir.driver_modules);
            return out;
        }
        let soc = self.board.soc.trim().to_ascii_uppercase();
        let defaults: &[&str] = if soc.starts_with("RK322") {
            &["rockchip_ir", "ir_nec_decoder", "uinput"]
        } else if soc.starts_with("S905")
            || soc.starts_with("S922")
            || soc.starts_with("A311")
            || soc.contains("MESON")
        {
            &["meson_ir", "ir_nec_decoder", "uinput"]
        } else if soc.starts_with("H6")
            || soc.starts_with("H313")
            || soc.starts_with("H3")
            || soc.starts_with("A64")
            || soc.contains("SUN")
        {
            &["sunxi_cir", "ir_nec_decoder", "uinput"]
        } else {
            &["gpio_ir_recv", "ir_nec_decoder", "uinput"]
        };
        let owned: Vec<String> = defaults.iter().map(|s| (*s).to_string()).collect();
        push_unique(&mut out, &mut seen, &owned);
        out
    }

    pub fn render_modules_load(&self) -> String {
        let mut out = String::from("# Auto-generated by linuxbox-schema (SSOT)\n");
        for m in self.effective_kernel_modules() {
            let _ = writeln!(out, "{m}");
        }
        out
    }

    pub fn effective_keymap_filename(&self) -> String {
        if let Some(ref rem) = self.remote
            && !rem.keymap_file.trim().is_empty()
        {
            return rem.keymap_file.trim().to_string();
        }
        self.board.ir.keymap.trim().to_string()
    }

    pub fn render_ir_actions_json(&self) -> String {
        let power_ints: Vec<u32> = if let Some(ref rem) = self.remote {
            rem.merged_power_scancodes(&self.board.ir.power_scancodes)
        } else {
            self.board.ir.power_scancodes.clone()
        };
        let power_hex: Vec<String> = power_ints.iter().map(|c| format!("0x{c:x}")).collect();

        let (linuxtv_map, pcbox_map, protocol) = if let Some(ref rem) = self.remote {
            (
                rem.actions.linuxtv.clone(),
                rem.actions.pcbox.clone(),
                rem.protocol.as_str(),
            )
        } else {
            let mut ltv = BTreeMap::new();
            for (k, v) in [
                ("KEY_POWER", "power:standby_3tap_poweroff"),
                ("KEY_F6", "mode:pcbox"),
                ("KEY_TV", "kodi:free_tv"),
                ("KEY_VIDEO", "kodi:search"),
                ("KEY_HOME", "kodi:home"),
                ("KEY_CONFIG", "kodi:accounts"),
                ("KEY_SETUP", "kodi:accounts"),
                ("KEY_MENU", "kodi:context_menu"),
                ("KEY_F1", "kodi:accounts"),
                ("KEY_F2", "kodi:ytfree"),
                ("KEY_F3", "kodi:disney"),
                ("KEY_F4", "led:cycle_preset"),
            ] {
                ltv.insert(k.to_string(), v.to_string());
            }
            let mut pc = BTreeMap::new();
            for (k, v) in [
                ("KEY_POWER", "power:standby_3tap_poweroff"),
                ("KEY_F6", "pcbox:toggle_mouse"),
                ("KEY_TV", "mode:linuxtv"),
                ("KEY_VIDEO", "mode:linuxtv"),
                ("KEY_HOME", "pcbox:web_hub"),
                ("KEY_CONFIG", "pcbox:settings"),
                ("KEY_SETUP", "pcbox:settings"),
                ("KEY_MENU", "pcbox:app_menu"),
                ("KEY_F1", "pcbox:web_hub"),
                ("KEY_F2", "pcbox:browser"),
                ("KEY_F3", "pcbox:files"),
                ("KEY_F4", "led:cycle_preset"),
            ] {
                pc.insert(k.to_string(), v.to_string());
            }
            (ltv, pc, self.board.ir.protocol.as_str())
        };

        let doc = serde_json::json!({
            "remote_id": self.effective_remote_id(),
            "protocol": protocol,
            "keymap": format!(
                "{}/{}",
                crate::defaults::DEFAULTS.paths.rc_keymaps_dir,
                self.effective_keymap_filename()
            ),
            "power_scancodes": power_hex,
            "linuxtv": linuxtv_map,
            "pcbox": pcbox_map,
        });
        serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string()) + "\n"
    }

    pub fn render_runtime_env(&self) -> String {
        let mut links_str = String::new();
        for (idx, l) in self.hub_links.iter().enumerate() {
            if idx > 0 {
                links_str.push(';');
            }
            let _ = write!(links_str, "{}|{}|{}", l.name, l.port, l.path);
        }

        let power_list = if let Some(ref rem) = self.remote {
            rem.merged_power_scancodes(&self.board.ir.power_scancodes)
        } else {
            self.board.ir.power_scancodes.clone()
        };
        let power_codes: Vec<String> = power_list.iter().map(|c| format!("0x{c:x}")).collect();

        let mut mods = self.board.wifi.blacklist_modules.clone();
        if self.board.wifi.blacklist_cpufreq && !mods.iter().any(|m| m == "cpufreq_dt") {
            mods.push("cpufreq_dt".to_string());
        }

        let kernel_mods = self.effective_kernel_modules().join(" ");
        let ir_mods = self.effective_ir_modules().join(" ");

        let km = self.effective_keymap_filename();
        let keymap_path = if km.is_empty() {
            String::new()
        } else {
            format!("{}/{km}", crate::defaults::DEFAULTS.paths.rc_keymaps_dir)
        };

        format!(
            "# Auto-generated by linuxbox-schema (SSOT)\n\
LINUXBOX_EDITION=\"{}\"\n\
LINUXBOX_DEFAULT_MODE=\"{}\"\n\
LINUXBOX_BOARD_ID=\"{}\"\n\
LINUXBOX_BOARD_SOC=\"{}\"\n\
LINUXBOX_BOARD_ARCH=\"{}\"\n\
LINUXBOX_KERNEL_MODULES=\"{}\"\n\
LINUXBOX_IR_MODULES=\"{}\"\n\
LINUXBOX_HOSTNAME=\"{}\"\n\
LINUXBOX_USER=\"{}\"\n\
LINUXBOX_LOCALE=\"{}\"\n\
LINUXBOX_KEYMAP_CONSOLE=\"{}\"\n\
LINUXBOX_KEYMAP_X11=\"{}\"\n\
LINUXBOX_THEME=\"{}\"\n\
LINUXBOX_BROWSER=\"{}\"\n\
LINUXBOX_XORG_DRIVER=\"{}\"\n\
LINUXBOX_AUDIO_OUTPUT=\"{}\"\n\
LINUXBOX_ALSA_HDMI_DEVICE=\"{}\"\n\
LINUXBOX_AUDIO_SAMPLE_RATE=\"{}\"\n\
LINUXBOX_HDMI_MODE=\"{}\"\n\
LINUXBOX_LEGACY_CAPTURE_MAX_PCLK_KHZ=\"{}\"\n\
LINUXBOX_BOOT_TIMEOUT_DS=\"{}\"\n\
LINUXBOX_CPU_GOVERNOR=\"{}\"\n\
LINUXBOX_GPU_GOVERNOR=\"{}\"\n\
LINUXBOX_GPU_POLLING_MS=\"{}\"\n\
LINUXBOX_THERMAL_WARN_HIGH_C=\"{}\"\n\
LINUXBOX_THERMAL_WARN_CLEAR_C=\"{}\"\n\
LINUXBOX_KODI_CACHE_MB=\"{}\"\n\
LINUXBOX_IRQ_BALANCE_MODE=\"{}\"\n\
LINUXBOX_IRQ_POLICY_FILE=\"{}\"\n\
LINUXBOX_WEB_HUB_PORT=\"{}\"\n\
LINUXBOX_WEB_HUB_LINKS=\"{}\"\n\
LINUXBOX_ZRAM_SIZE_MB=\"{}\"\n\
LINUXBOX_ZRAM_ALGO=\"{}\"\n\
LINUXBOX_SWAPPINESS=\"{}\"\n\
LINUXBOX_BLACKLIST_MODULES=\"{}\"\n\
LINUXBOX_SARADC_THRESHOLD=\"{}\"\n\
LINUXBOX_MASKROM_HOLD_SEC=\"{}\"\n\
LINUXBOX_ALLOW_DESTRUCTIVE_MASKROM=\"{}\"\n\
LINUXBOX_REMOTE_ID=\"{}\"\n\
LINUXBOX_IR_KEYMAP=\"{}\"\n\
LINUXBOX_IR_ACTIONS_FILE=\"{}\"\n\
LINUXBOX_POWER_SCANCODES=\"{}\"\n\
LINUXBOX_IR_POWER_ACTION=\"{}\"\n\
LINUXBOX_POWER_TRIPLE_TAP_WINDOW_MS=\"{}\"\n",
            self.effective_edition_id(),
            self.effective_default_mode(),
            self.board.id,
            self.board.soc,
            self.board.arch,
            kernel_mods,
            ir_mods,
            self.config.device.hostname,
            self.config.device.user,
            self.config.desktop.locale,
            self.config.desktop.keymap_console,
            self.config.desktop.keymap_x11,
            self.config.desktop.theme,
            self.config.desktop.browser,
            self.xorg_driver.as_str(),
            self.config.desktop.audio_output.as_str(),
            self.board.audio.alsa_hdmi_device,
            self.board.audio.sample_rate,
            self.board.display.kodi_hdmi_profile,
            self.board.display.legacy_capture_max_pclk_khz,
            self.board.display.boot_timeout_ds,
            self.board.performance.cpu_governor,
            self.board.performance.gpu_governor,
            self.board.performance.gpu_polling_ms,
            self.board.performance.thermal_warn_high_c,
            self.board.performance.thermal_warn_clear_c,
            self.board.performance.kodi_cache_mb,
            self.board.performance.irq_balance_mode.as_str(),
            crate::defaults::DEFAULTS.paths.irq_policy_conf,
            self.config.desktop.web_hub_port,
            links_str,
            self.zram_mb,
            self.zram_algo,
            self.swappiness,
            mods.join(" "),
            self.board.buttons.saradc_threshold,
            self.board.buttons.maskrom_hold_sec,
            if self.board.buttons.allow_destructive_maskrom {
                "1"
            } else {
                "0"
            },
            self.effective_remote_id(),
            keymap_path,
            crate::defaults::DEFAULTS.paths.ir_actions_json,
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
            "/dts-v1/;\n/plugin/;\n\n/ {\n\tfragment@0 {\n\t\ttarget-path = \"/\";\n\t\t__overlay__ {\n\t\t\tlinuxbox-leds {\n\t\t\t\tcompatible = \"gpio-leds\";\n\t\t\t\tstatus = \"okay\";\n",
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
            "# Auto-generated by LinuxBox linuxbox-schema (SSOT)\n\
pcm.linuxbox_softvol {{\n\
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
    slave.pcm \"linuxbox_softvol\"\n\
}}\n\
ctl.!default {{\n\
    type hw\n\
    card {card}\n\
}}\n"
        )
    }

    pub fn render_sysctl_conf(&self) -> String {
        format!(
            "vm.swappiness={}\nvm.page-cluster=0\nvm.vfs_cache_pressure=60\nvm.dirty_background_ratio=5\nvm.dirty_ratio=15\nvm.min_free_kbytes=16384\nvm.oom_kill_allocating_task=0\n",
            self.swappiness
        )
    }

    pub fn render_irq_policy_conf(&self) -> String {
        let hw = &crate::defaults::DEFAULTS.hardware;
        let mut out = format!(
            "# Auto-generated by linuxbox-schema (SSOT)\n\
             MODE={}\n\
             NET={}\n\
             STORAGE={}\n\
             DISPLAY={}\n\
             GPU_VPU={}\n\
             USB_DMA={}\n\
             SKIP={}\n",
            self.board.performance.irq_balance_mode.as_str(),
            hw.irq_pattern_net,
            hw.irq_pattern_storage,
            hw.irq_pattern_display,
            hw.irq_pattern_gpu_vpu,
            hw.irq_pattern_usb_dma,
            hw.irq_pattern_skip,
        );
        for rule in &self.board.performance.irq_rules {
            let _ = writeln!(out, "RULE\t{}\t{}", rule.target.trim(), rule.pattern.trim());
        }
        out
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
        let default_label = if self.effective_default_mode() == "pcbox" {
            "PCBox_Desktop"
        } else {
            "LinuxTV_Kodi"
        };
        format!(
            concat!(
                "MENU TITLE LinuxBox / LinuxTV Boot Menu\n",
                "PROMPT 1\n",
                "TIMEOUT {}\n",
                "DEFAULT {}\n\n",
                "LABEL LinuxTV_Kodi\n",
                "\tMENU LABEL LinuxTV (Kodi GBM + HW GPU/VPU)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=linuxtv\n\n",
                "LABEL PCBox_Desktop\n",
                "\tMENU LABEL PCBox Desktop (E16 + Web Hub)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=pcbox\n\n",
                "LABEL LinuxBox_Recovery\n",
                "\tMENU LABEL LinuxBox Recovery (Fallback DTB)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=pcbox\n",
            ),
            self.board.display.boot_timeout_ds,
            default_label,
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
        ("config.schema.json", serde_json::to_string_pretty(&schema_for!(UserConfig))?),
        (
            "defaults.schema.json",
            serde_json::to_string_pretty(&schema_for!(crate::defaults::DefaultsSpec))?,
        ),
        ("edition.schema.json", serde_json::to_string_pretty(&schema_for!(EditionSpec))?),
        (
            "i18n.schema.json",
            serde_json::to_string_pretty(&schema_for!(linuxbox_i18n::I18nCatalogSchema))?,
        ),
        ("profile.schema.json", serde_json::to_string_pretty(&schema_for!(ProfileSpec))?),
        ("remote.schema.json", serde_json::to_string_pretty(&schema_for!(RemoteSpec))?),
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
