use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::{LedSemanticsSpec, XorgDriver};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UserConfig {
    pub board: String,
    #[serde(default)]
    pub profiles: Vec<String>,
    pub device: DeviceConfig,
    #[serde(default)]
    pub leds: LedUserConfig,
    #[serde(default)]
    pub power: PowerUserConfig,
    #[serde(default)]
    pub desktop: DesktopConfig,
    #[serde(default)]
    pub memory: MemoryOverride,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeviceConfig {
    pub hostname: String,
    #[serde(default)]
    pub mdns_hostname: String,
    pub user: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default)]
    pub ssh_password: String,
    #[serde(default)]
    pub ssh_pubkey_path: String,
    #[serde(default = "default_usb_ip")]
    pub usb_gadget_ip: String,
}

fn default_ssh_port() -> u16 {
    22
}

fn default_usb_ip() -> String {
    "172.16.42.1".to_string()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PowerLedMode {
    #[default]
    GreenPure,
    LightGreenMix,
    Lime,
    Orange,
    RedWeak,
    RedStrong,
    Breathe,
    RedStandby,
    Off,
}

impl PowerLedMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GreenPure => "green_pure",
            Self::LightGreenMix => "light_green_mix",
            Self::Lime => "lime",
            Self::Orange => "orange",
            Self::RedWeak => "red_weak",
            Self::RedStrong => "red_strong",
            Self::Breathe => "breathe",
            Self::RedStandby => "red_standby",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NetLedMode {
    #[default]
    Activity,
    ActivityOrange,
    SolidGreen,
    SolidLime,
    SolidOrange,
    SolidRedWeak,
    SolidRedStrong,
    SolidRed,
    Off,
}

impl NetLedMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::ActivityOrange => "activity_orange",
            Self::SolidGreen => "solid_green",
            Self::SolidLime => "solid_lime",
            Self::SolidOrange => "solid_orange",
            Self::SolidRedWeak => "solid_red_weak",
            Self::SolidRedStrong => "solid_red_strong",
            Self::SolidRed => "solid_red",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedBehaviorPreset {
    #[default]
    Standard,
    Cinema,
    Stealth,
    NightDim,
    Diagnostic,
}

impl LedBehaviorPreset {
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::Cinema,
        Self::Stealth,
        Self::NightDim,
        Self::Diagnostic,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Cinema => "cinema",
            Self::Stealth => "stealth",
            Self::NightDim => "night_dim",
            Self::Diagnostic => "diagnostic",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Standard => "Padrao equilibrado: Power verde/lime/laranja e red_weak visivel em standby; Net diferencia Ethernet (verde) de Wi-Fi (lime) com blink TX/RX.",
            Self::Cinema => "Sala/TV: remove piscadas TX/RX no Ethernet/Wi-Fi mantendo status continuo e standby red_weak.",
            Self::Stealth => "Discreto/Quarto: apaga Power (online e standby) e Net em uso normal; acende apenas em busy, warning, falha de rede ou shutdown.",
            Self::NightDim => "Noturno suave: sem piscadas e intensidade sugerida de 35% (mantendo standby red_weak legivel).",
            Self::Diagnostic => "Diagnostico: destaca busy, warning, net_degraded e net_down com blink.",
        }
    }

    pub fn suggested_intensity_pct(self) -> Option<u8> {
        match self {
            Self::NightDim => Some(35),
            _ => None,
        }
    }

    pub fn suggested_standby_intensity_pct(self) -> Option<u8> {
        match self {
            Self::NightDim => Some(100),
            _ => None,
        }
    }

    pub fn role_overrides(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Standard => &[],
            Self::Cinema => &[
                ("booting", "green"),
                ("net_eth_txrx", "net_green"),
                ("net_wifi_txrx", "net_lime"),
            ],
            Self::Stealth => &[
                ("booting", "green"),
                ("online", "off"),
                ("standby", "off"),
                ("net_eth_idle", "net_off"),
                ("net_eth_txrx", "net_off"),
                ("net_wifi_idle", "net_off"),
                ("net_wifi_txrx", "net_off"),
            ],
            Self::NightDim => &[
                ("booting", "green"),
                ("net_eth_txrx", "net_green"),
                ("net_wifi_txrx", "net_lime"),
                ("standby", "red_weak"),
            ],
            Self::Diagnostic => &[
                ("busy", "blink:lime"),
                ("warning", "blink:orange"),
                ("net_degraded", "blink:net_orange"),
                ("net_down", "blink:net_red_strong"),
            ],
        }
    }

    pub fn apply_to(self, base: &LedSemanticsSpec) -> LedSemanticsSpec {
        let mut out = base.clone();
        for &(role, target) in self.role_overrides() {
            out.set_role(role, target.to_string());
        }
        out
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedEffect {
    #[default]
    Solid,
    Breathe,
    Heartbeat,
    DualWave,
    WarmShift,
    Candle,
}

impl LedEffect {
    pub const ALL: [Self; 6] = [
        Self::Solid,
        Self::Breathe,
        Self::Heartbeat,
        Self::DualWave,
        Self::WarmShift,
        Self::Candle,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Breathe => "breathe",
            Self::Heartbeat => "heartbeat",
            Self::DualWave => "dual_wave",
            Self::WarmShift => "warm_shift",
            Self::Candle => "candle",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedEffectSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl LedEffectSpeed {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slow => "slow",
            Self::Normal => "normal",
            Self::Fast => "fast",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedSemanticsOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub booting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutdown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub night: Option<String>,
    #[serde(default, alias = "net_idle", skip_serializing_if = "Option::is_none")]
    pub net_eth_idle: Option<String>,
    #[serde(default, alias = "net_txrx", skip_serializing_if = "Option::is_none")]
    pub net_eth_txrx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_wifi_idle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_wifi_txrx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_degraded: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_down: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_off: Option<String>,
}

impl LedSemanticsOverride {
    pub fn entries(&self) -> [(&'static str, Option<&str>); 14] {
        [
            ("booting", self.booting.as_deref()),
            ("online", self.online.as_deref()),
            ("busy", self.busy.as_deref()),
            ("warning", self.warning.as_deref()),
            ("standby", self.standby.as_deref()),
            ("shutdown", self.shutdown.as_deref()),
            ("night", self.night.as_deref()),
            ("net_eth_idle", self.net_eth_idle.as_deref()),
            ("net_eth_txrx", self.net_eth_txrx.as_deref()),
            ("net_wifi_idle", self.net_wifi_idle.as_deref()),
            ("net_wifi_txrx", self.net_wifi_txrx.as_deref()),
            ("net_degraded", self.net_degraded.as_deref()),
            ("net_down", self.net_down.as_deref()),
            ("net_off", self.net_off.as_deref()),
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedUserConfig {
    /// Preset de comportamento semantico (standard, cinema, stealth, night_dim, diagnostic).
    #[serde(default)]
    pub preset: LedBehaviorPreset,
    #[serde(default)]
    pub power_mode: PowerLedMode,
    #[serde(default)]
    pub net_mode: NetLedMode,
    /// Dimmer global em regime normal (5..=100%).
    #[serde(default = "default_intensity")]
    pub intensity_pct: u8,
    /// Dimmer especifico durante standby (5..=100%). Quando definido, substitui `intensity_pct` no standby.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby_intensity_pct: Option<u8>,
    /// Efeito visual animado em wake/online (solid, breathe, heartbeat, dual_wave, warm_shift, candle).
    #[serde(default)]
    pub effect: LedEffect,
    /// Velocidade dos efeitos visuais animados (slow, normal, fast).
    #[serde(default)]
    pub effect_speed: LedEffectSpeed,
    /// Sobrescritas manuais por papel semantico (`[leds.semantics]`). Tem prioridade sobre `preset`.
    #[serde(default)]
    pub semantics: LedSemanticsOverride,
}

impl LedUserConfig {
    pub fn resolve_semantics(&self, board_base: &LedSemanticsSpec) -> LedSemanticsSpec {
        let mut out = self.preset.apply_to(board_base);
        for (role, val) in self.semantics.entries() {
            if let Some(target) = val {
                out.set_role(role, target.to_string());
            }
        }
        out
    }

    pub fn effective_standby_intensity_pct(&self) -> Option<u8> {
        self.standby_intensity_pct
            .or_else(|| self.preset.suggested_standby_intensity_pct())
    }
}

impl Default for LedUserConfig {
    fn default() -> Self {
        Self {
            preset: LedBehaviorPreset::Standard,
            power_mode: PowerLedMode::GreenPure,
            net_mode: NetLedMode::Activity,
            intensity_pct: 100,
            standby_intensity_pct: None,
            effect: LedEffect::Solid,
            effect_speed: LedEffectSpeed::Normal,
            semantics: LedSemanticsOverride::default(),
        }
    }
}

fn default_intensity() -> u8 {
    100
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IrPowerAction {
    #[default]
    #[serde(rename = "standby_3tap_poweroff")]
    Standby3tapPoweroff,
    StandbyToggle,
    Poweroff,
}

impl IrPowerAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standby3tapPoweroff => "standby_3tap_poweroff",
            Self::StandbyToggle => "standby_toggle",
            Self::Poweroff => "poweroff",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PowerUserConfig {
    /// Acao ao pressionar Power no controle remoto IR (standby_3tap_poweroff, standby_toggle, poweroff).
    #[serde(default)]
    pub button_action: IrPowerAction,
    /// Janela em ms entre toques no Power para confirmar desligamento em 3 toques.
    #[serde(default = "default_triple_tap_window_ms")]
    pub triple_tap_window_ms: u32,
}

impl Default for PowerUserConfig {
    fn default() -> Self {
        Self {
            button_action: IrPowerAction::Standby3tapPoweroff,
            triple_tap_window_ms: default_triple_tap_window_ms(),
        }
    }
}

fn default_triple_tap_window_ms() -> u32 {
    2500
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioOutput {
    #[default]
    Hdmi,
    Analog,
    Spdif,
}

impl AudioOutput {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hdmi => "hdmi",
            Self::Analog => "analog",
            Self::Spdif => "spdif",
        }
    }

    pub fn alsa_card(self) -> &'static str {
        match self {
            Self::Hdmi => "HDMI",
            Self::Analog => "analog",
            Self::Spdif => "SPDIF",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DesktopConfig {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_browser")]
    pub browser: String,
    #[serde(default)]
    pub xorg_driver: Option<XorgDriver>,
    #[serde(default)]
    pub audio_output: AudioOutput,
    #[serde(default = "default_web_hub_port")]
    pub web_hub_port: u16,
    #[serde(default = "default_keymap_console")]
    pub keymap_console: String,
    #[serde(default = "default_keymap_x11")]
    pub keymap_x11: String,
    #[serde(default = "default_locale")]
    pub locale: String,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            browser: default_browser(),
            xorg_driver: None,
            audio_output: AudioOutput::default(),
            web_hub_port: default_web_hub_port(),
            keymap_console: default_keymap_console(),
            keymap_x11: default_keymap_x11(),
            locale: default_locale(),
        }
    }
}

fn default_theme() -> String {
    "Nura-CyberDark".to_string()
}

fn default_browser() -> String {
    "firefox-esr".to_string()
}

fn default_web_hub_port() -> u16 {
    8080
}

fn default_keymap_console() -> String {
    "br-abnt2".to_string()
}

fn default_keymap_x11() -> String {
    "br".to_string()
}

fn default_locale() -> String {
    "pt_BR.UTF-8".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct MemoryOverride {
    pub zram_mb: Option<u32>,
    pub zram_algo: Option<String>,
    pub swappiness: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuntimeState {
    #[serde(default)]
    pub last_discovered_ip: String,
    #[serde(default)]
    pub last_discovered_mac: String,
    #[serde(default)]
    pub last_ota_at: String,
    #[serde(default)]
    pub last_board: String,
    #[serde(default)]
    pub last_manifest_sha256: String,
    #[serde(default)]
    pub last_test_passed: usize,
    #[serde(default)]
    pub last_test_failed: usize,
    #[serde(default)]
    pub last_test_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SourcesManifest {
    pub version: String,
    pub rkbin: RkbinSource,
    #[serde(default)]
    pub nura: NuraSource,
    pub alpine: AlpineSource,
    pub images: ImagesManifest,
    #[serde(default)]
    pub kodi: KodiSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RkbinSource {
    pub loader_name: String,
    pub loader_url: String,
    #[serde(default)]
    pub loader_sha256: String,
    pub repo_url: String,
    #[serde(default)]
    pub alt_loader_url: String,
    #[serde(default)]
    pub rkdeveloptool_url: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct NuraSource {
    #[serde(default)]
    pub home_url: String,
    #[serde(default)]
    pub wiki_url: String,
    #[serde(default)]
    pub pmbootstrap_repo: String,
    #[serde(default)]
    pub pmaports_repo: String,
    #[serde(default)]
    pub device_target: String,
    #[serde(default)]
    pub repo_mirror: String,
    #[serde(default)]
    pub images_url: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AlpineSource {
    pub branch: String,
    pub mirror: String,
    #[serde(default)]
    pub repos: Vec<String>,
    pub pmbootstrap_repo: String,
    #[serde(default)]
    pub minirootfs_url: String,
    #[serde(default)]
    pub minirootfs_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImagesManifest {
    pub armbian: ImageSource,
    pub libreelec: ImageSource,
    #[serde(default)]
    pub multitool: Option<ImageSource>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ImageSource {
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub releases_url: String,
    #[serde(default)]
    pub releases_api_url: String,
    #[serde(default)]
    pub asset_contains: Vec<String>,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct KodiRepoSource {
    pub id: String,
    pub xml_url: String,
    pub datadir: String,
    #[serde(default)]
    pub zip_fallback_id: String,
    #[serde(default)]
    pub zip_fallback_url: String,
    #[serde(default)]
    pub project_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct KodiSource {
    #[serde(default)]
    pub release_series: String,
    #[serde(default)]
    pub widevine_modules_url: String,
    #[serde(default)]
    pub widevine_base_url: String,
    #[serde(default)]
    pub repos: Vec<KodiRepoSource>,
}
