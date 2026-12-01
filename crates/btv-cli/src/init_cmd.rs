use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use btv_schema::{load_board, load_profiles, validate_all, UserConfig};

#[derive(Debug, Clone)]
pub struct InitOptions {
    pub board: String,
    pub profiles: Vec<String>,
    pub user: String,
    pub hostname: String,
    pub ssh_pubkey: Option<String>,
    pub ssh_password: Option<String>,
    pub led_preset: String,
    pub out: PathBuf,
    pub force: bool,
}

impl Default for InitOptions {
    fn default() -> Self {
        Self {
            board: "btv-e9-xt-mx5".to_string(),
            profiles: vec![
                "base-desktop".to_string(),
                "hub-sala".to_string(),
                "linuxtv".to_string(),
            ],
            user: "box".to_string(),
            hostname: "box".to_string(),
            ssh_pubkey: None,
            ssh_password: None,
            led_preset: "standard".to_string(),
            out: PathBuf::from("btv.toml"),
            force: false,
        }
    }
}

pub fn detect_default_ssh_pubkey() -> Option<String> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    for rel in ["id_ed25519.pub", "id_rsa.pub"] {
        if home.join(".ssh").join(rel).is_file() {
            return Some(format!("~/.ssh/{rel}"));
        }
    }
    None
}

fn toml_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn render_init_toml(opts: &InitOptions, pubkey_path: &str, password: &str) -> String {
    let profiles_arr = opts
        .profiles
        .iter()
        .map(|p| format!("\"{}\"", toml_escape(p.trim())))
        .collect::<Vec<_>>()
        .join(", ");

    format!(
        "# ==============================================================================\n\
# AlpineBox — Configuracao gerada via 'btv init'\n\
# ==============================================================================\n\
\n\
board = \"{board}\"\n\
profiles = [{profiles_arr}]\n\
\n\
[device]\n\
hostname = \"{hostname}\"\n\
mdns_hostname = \"{hostname}.local\"\n\
user = \"{user}\"\n\
ssh_port = 22\n\
ssh_password = \"{password}\"\n\
ssh_pubkey_path = \"{pubkey}\"\n\
usb_gadget_ip = \"172.16.42.1\"\n\
\n\
[leds]\n\
preset = \"{preset}\"\n\
power_mode = \"green_pure\"\n\
net_mode = \"activity\"\n\
intensity_pct = 100\n\
effect = \"solid\"\n\
effect_speed = \"normal\"\n\
\n\
[power]\n\
button_action = \"standby_3tap_poweroff\"\n\
triple_tap_window_ms = 2500\n\
\n\
[desktop]\n\
theme = \"Nura-CyberDark\"\n\
browser = \"firefox-esr\"\n\
xorg_driver = \"fbdev\"\n\
audio_output = \"hdmi\"\n\
web_hub_port = 8080\n\
keymap_console = \"br-abnt2\"\n\
keymap_x11 = \"br\"\n\
locale = \"pt_BR.UTF-8\"\n\
\n\
[memory]\n\
zram_mb = 384\n\
zram_algo = \"lz4\"\n\
swappiness = 35\n",
        board = toml_escape(&opts.board),
        profiles_arr = profiles_arr,
        hostname = toml_escape(&opts.hostname),
        user = toml_escape(&opts.user),
        password = toml_escape(password),
        pubkey = toml_escape(pubkey_path),
        preset = toml_escape(&opts.led_preset),
    )
}

pub fn run_init(root: &Path, opts: &InitOptions) -> Result<PathBuf> {
    let out_path = if opts.out.is_absolute() {
        opts.out.clone()
    } else {
        root.join(&opts.out)
    };

    if out_path.exists() && !opts.force {
        bail!(
            "Arquivo '{}' ja existe. Use --force para sobrescrever.",
            out_path.display()
        );
    }

    let board = load_board(&root.join("boards"), &opts.board)
        .with_context(|| format!("Placa '{}' invalida", opts.board))?;
    let profiles = load_profiles(&root.join("profiles"), &opts.profiles)
        .with_context(|| format!("Perfis invalidos: {}", opts.profiles.join(", ")))?;

    let pubkey_path = match &opts.ssh_pubkey {
        Some(p) => p.trim().to_string(),
        None => detect_default_ssh_pubkey().unwrap_or_default(),
    };
    let password = match &opts.ssh_password {
        Some(pw) => pw.clone(),
        None if !pubkey_path.is_empty() => String::new(),
        None => "1".to_string(),
    };

    let rendered = render_init_toml(opts, &pubkey_path, &password);
    let parsed: UserConfig = toml::from_str(&rendered)
        .context("Configuracao gerada nao eh TOML valido para UserConfig")?;
    validate_all(&parsed, &board, &profiles)
        .context("Configuracao gerada falhou na validacao SSOT")?;

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(&out_path, rendered.as_bytes())
        .with_context(|| format!("Falha ao gravar '{}'", out_path.display()))?;

    println!(
        "[init] Configuracao gravada em '{}' | Placa: {} | Perfis: {} | LED preset: {}",
        out_path.display(),
        board.id,
        opts.profiles.join(", "),
        opts.led_preset
    );
    if !pubkey_path.is_empty() {
        println!("[init] Chave SSH publica configurada: {pubkey_path}");
    }
    if password == "1" {
        println!(
            "[aviso] Nenhuma chave SSH detectada; usando ssh_password = \"1\" para setup inicial. \
Altere a senha na Box ('passwd {}') ou informe --ssh-pubkey antes de deixar em producao.",
            opts.user
        );
    }
    println!("[init] Proximos passos:");
    println!("  1. Box ja com Alpine:  btv discover  ->  btv deploy --host <IP>");
    println!("  2. Imagem nova do zero: btv build --target fusion --base-image <armbian.img.xz> --compress  ->  btv flash");
    Ok(out_path)
}
