use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::XorgDriver;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UserConfig {
    pub board: String,
    #[serde(default)]
    pub profiles: Vec<String>,
    pub device: DeviceConfig,
    #[serde(default)]
    pub leds: LedUserConfig,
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedUserConfig {
    #[serde(default)]
    pub power_mode: PowerLedMode,
    #[serde(default)]
    pub net_mode: NetLedMode,
    #[serde(default = "default_intensity")]
    pub intensity_pct: u8,
}

impl Default for LedUserConfig {
    fn default() -> Self {
        Self {
            power_mode: PowerLedMode::GreenPure,
            net_mode: NetLedMode::Activity,
            intensity_pct: 100,
        }
    }
}

fn default_intensity() -> u8 {
    100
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
    pub alpine: AlpineSource,
    pub images: ImagesManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RkbinSource {
    pub loader_name: String,
    pub loader_url: String,
    #[serde(default)]
    pub loader_sha256: String,
    pub repo_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AlpineSource {
    pub branch: String,
    pub mirror: String,
    #[serde(default)]
    pub repos: Vec<String>,
    pub pmbootstrap_repo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImagesManifest {
    pub armbian: ImageSource,
    pub libreelec: ImageSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImageSource {
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
}
