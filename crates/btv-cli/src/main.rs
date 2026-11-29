use std::env;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use inquire::Select;

use btv_cli::builder_cmd::{run_build, run_flash, BuildTarget, RunnerKind};
use btv_cli::context::AppContext;
use btv_cli::discover::discover_box;
use btv_cli::dtb::extract_dtbs_from_image;
use btv_cli::leds::{handle_leds, LedsAction};
use btv_cli::logs::capture_logs;
use btv_cli::ota::run_ota;
use btv_cli::ssh::{resolve_ssh_target, run_interactive_ssh};
use btv_cli::stage::render_to_dir;
use btv_cli::test_suite::{run_ssh_tests, TestSuiteKind};
use btv_cli::uart::run_uart_monitor;
use btv_schema::export_json_schemas;

#[derive(Debug, Parser)]
#[command(name = "btv", version, about = "AlpineBTV — CLI multiplataforma SSOT para TV Box RK322x / BTV E9")]
pub struct Cli {
    /// Diretorio raiz do repositorio (boards/, profiles/, assets/)
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    /// Caminho para o arquivo de configuracao do usuario (padrao: btv.toml ou btv.example.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Uso interno para SSH_ASKPASS multiplataforma
    #[arg(long, hide = true)]
    pub internal_askpass: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Valida btv.toml, placa, perfis OpenRC e manifesto de fontes
    Validate,
    /// Operacoes sobre JSON Schemas SSOT
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },
    /// Materializa assets/, configs SSOT (runtime.env, leds.conf, overlay DTS) e build-plan.json
    Render {
        #[arg(long, default_value = ".btv/stage")]
        out: PathBuf,
    },
    /// Localiza a TV Box na rede local via DNS/mDNS e varredura paralela porta 22
    Discover {
        #[arg(long)]
        subnet: Option<String>,
    },
    /// Envia e aplica atualizacao OTA completa via SSH em conexao unica
    Ota {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Abre sessao SSH interativa com a TV Box
    Ssh {
        #[arg(long)]
        host: Option<String>,
    },
    /// Captura logs completos da Box (dmesg, OpenRC, DRM, /tmp/btv-browser.log, LEDs)
    Logs {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Executa bateria automatizada de testes E2E via SSH na TV Box
    Test {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, value_enum, default_value_t = TestSuiteKind::All)]
        suite: TestSuiteKind,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Controle, calibracao Tri-State, poda pinmux e Device Tree Overlay de LEDs
    Leds {
        #[command(subcommand)]
        action: LedsAction,
    },
    /// Monitor serial UART multiplataforma (COMx / /dev/ttyUSBx)
    Uart {
        #[arg(long)]
        port: Option<String>,
        #[arg(long, default_value_t = 115200)]
        baud: u32,
    },
    /// Extrai DTBs (0xd00dfeed) e hardware map de imagens Android/eMMC nativamente
    ExtractDtb {
        image: PathBuf,
        #[arg(long, default_value = ".btv/extracted_dtb")]
        out: PathBuf,
        #[arg(long, default_value_t = 16)]
        max: usize,
    },
    /// Monta imagem de boot usando builder Linux (nativo, WSL2 ou Docker)
    Build {
        #[arg(long, value_enum, default_value_t = BuildTarget::Fusion)]
        target: BuildTarget,
        #[arg(long, value_enum, default_value_t = RunnerKind::Auto)]
        runner: RunnerKind,
        #[arg(long)]
        base_image: Option<PathBuf>,
    },
    /// Grava imagem na eMMC via rkdeveloptool (Linux nativo ou WSL2/usbipd no Windows)
    Flash {
        #[arg(long)]
        image: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum SchemaAction {
    /// Exporta os JSON Schemas para autocomplete/validacao no editor
    Export {
        #[arg(long, default_value = "schemas")]
        out: PathBuf,
    },
}

fn run_interactive_menu(root_opt: Option<&PathBuf>, config_opt: Option<&PathBuf>) -> Result<()> {
    let mut ctx = AppContext::load(root_opt.map(|p| p.as_path()), config_opt.map(|p| p.as_path()))?;
    loop {
        let state_ip = if ctx.state.last_discovered_ip.is_empty() {
            "(nao descoberto)".to_string()
        } else {
            ctx.state.last_discovered_ip.clone()
        };
        println!(
            "\n=== AlpineBTV v{} | Placa: {} | IP: {} ===",
            env!("CARGO_PKG_VERSION"),
            ctx.board.id,
            state_ip
        );
        let options = vec![
            "1. Descobrir Box na rede (Sherlock SSH)",
            "2. Aplicar OTA completo via SSH (corrige navegador, LEDs, OpenRC)",
            "3. Capturar logs e diagnostico da Box",
            "4. Abrir terminal SSH na Box",
            "5. Central de LEDs (Status / Probe seguro / Gerar DTS)",
            "6. Monitor Serial UART",
            "7. Extrair DTB de imagem Android/eMMC",
            "8. Validar SSOT & Exportar JSON Schemas",
            "9. Montar imagem Linux (Build)",
            "T. Executar suite de testes automatizados SSH (btv test)",
            "0. Sair",
        ];
        let choice = Select::new("Escolha uma acao:", options).prompt()?;
        match choice.chars().next() {
            Some('1') => {
                let _ = discover_box(&mut ctx, None)?;
            }
            Some('2') => {
                if let Err(e) = run_ota(&mut ctx, None, false, None) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('3') => {
                if let Err(e) = capture_logs(&mut ctx, None, None) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('4') => {
                let ip = resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip);
                if let Err(e) = run_interactive_ssh(&ip, &ctx.config.device, None) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('5') => {
                let led_opts = vec![
                    "Status dos LEDs na Box",
                    "Inspecionar pinos livres (Poda pinmux)",
                    "Calibrador Tri-State deterministico (5+ cores)",
                    "Ciclo de teste visual (test-cycle)",
                    "Probe legado seguro (GPIO ioctl)",
                    "Gerar btv-leds-overlay.dts local",
                ];
                let lc = Select::new("LEDs:", led_opts).prompt()?;
                let act = if lc.starts_with("Status") {
                    LedsAction::Status { host: None }
                } else if lc.starts_with("Inspecionar") {
                    LedsAction::Inspect { host: None, json: false }
                } else if lc.starts_with("Calibrador") {
                    LedsAction::Calibrate { host: None, all_free: false }
                } else if lc.starts_with("Ciclo") {
                    LedsAction::TestCycle { host: None, delay: 1.5 }
                } else if lc.starts_with("Probe") {
                    LedsAction::Probe { host: None }
                } else {
                    LedsAction::GenDts { out: None }
                };
                if let Err(e) = handle_leds(&mut ctx, act) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('6') => {
                if let Err(e) = run_uart_monitor(&ctx, None, 115200) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('7') => {
                let img = inquire::Text::new("Caminho da imagem (.img):").prompt()?;
                let out_dir = ctx.root.join(".btv/extracted_dtb");
                match extract_dtbs_from_image(PathBuf::from(img).as_path(), &out_dir, 16) {
                    Ok((dtbs, rep)) => println!(
                        "[extract-dtb] {} DTBs extraidos. Relatorio: {}",
                        dtbs.len(),
                        rep.display()
                    ),
                    Err(e) => eprintln!("[erro] {e}"),
                }
            }
            Some('8') => {
                let written = export_json_schemas(&ctx.root.join("schemas"))?;
                println!("[validate] Config, board e {} perfis validos! Schemas: {}", ctx.profiles.len(), written.len());
            }
            Some('9') => {
                if let Err(e) = run_build(&ctx, BuildTarget::Fusion, RunnerKind::Auto, None) {
                    eprintln!("[erro] {e}");
                }
            }
            Some('T') => {
                if let Err(e) = run_ssh_tests(&mut ctx, None, TestSuiteKind::All, false, None) {
                    eprintln!("[erro] {e}");
                }
            }
            _ => break,
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    if env::var("BTV_ASKPASS_ACTIVE").as_deref() == Ok("1") {
        if let Ok(secret) = env::var("BTV_ASKPASS_SECRET") {
            println!("{secret}");
        }
        return Ok(());
    }

    let cli = Cli::parse();

    if cli.internal_askpass {
        if let Ok(secret) = env::var("BTV_ASKPASS_SECRET") {
            println!("{secret}");
        }
        return Ok(());
    }

    let root_opt = cli.root.as_deref();
    let cfg_opt = cli.config.as_deref();

    let Some(cmd) = cli.command else {
        return run_interactive_menu(cli.root.as_ref(), cli.config.as_ref());
    };

    match cmd {
        Commands::Validate => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            println!(
                "[OK] Config '{}' | Placa '{}' ({}, {}MB RAM) | Perfis: {} | LEDs: {}",
                ctx.config_path.display(),
                ctx.board.id,
                ctx.board.soc,
                ctx.board.ram_mb,
                ctx.profiles
                    .iter()
                    .map(|p| p.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                ctx.board.leds.len()
            );
        }
        Commands::Schema { action } => match action {
            SchemaAction::Export { out } => {
                let root = btv_cli::context::resolve_repo_root(root_opt)?;
                let target = if out.is_absolute() { out } else { root.join(out) };
                let files = export_json_schemas(&target)?;
                for f in files {
                    println!("[schema] {}", f.display());
                }
            }
        },
        Commands::Render { out } => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            let target = if out.is_absolute() { out } else { ctx.root.join(out) };
            render_to_dir(&ctx, &target)?;
            println!("[render] SSOT e assets materializados em '{}'", target.display());
        }
        Commands::Discover { subnet } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            let _ = discover_box(&mut ctx, subnet.as_deref())?;
        }
        Commands::Ota { host, dry_run, out } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            run_ota(&mut ctx, host.as_deref(), dry_run, out.as_deref())?;
        }
        Commands::Ssh { host } => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            let ip = resolve_ssh_target(host.as_deref(), &ctx.config.device, &ctx.state.last_discovered_ip);
            run_interactive_ssh(&ip, &ctx.config.device, None)?;
        }
        Commands::Logs { host, out } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            let _ = capture_logs(&mut ctx, host.as_deref(), out.as_deref())?;
        }
        Commands::Test {
            host,
            suite,
            json,
            out,
        } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            let _ = run_ssh_tests(&mut ctx, host.as_deref(), suite, json, out.as_deref())?;
        }
        Commands::Leds { action } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            handle_leds(&mut ctx, action)?;
        }
        Commands::Uart { port, baud } => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            run_uart_monitor(&ctx, port.as_deref(), baud)?;
        }
        Commands::ExtractDtb { image, out, max } => {
            let root = btv_cli::context::resolve_repo_root(root_opt)?;
            let target = if out.is_absolute() { out } else { root.join(out) };
            let (dtbs, rep) = extract_dtbs_from_image(&image, &target, max)?;
            println!(
                "[extract-dtb] {} DTB(s) extraido(s) em '{}'. Relatorio: '{}'",
                dtbs.len(),
                target.display(),
                rep.display()
            );
        }
        Commands::Build {
            target,
            runner,
            base_image,
        } => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            run_build(&ctx, target, runner, base_image.as_deref())?;
        }
        Commands::Flash { image } => {
            let ctx = AppContext::load(root_opt, cfg_opt)?;
            run_flash(&ctx, image.as_deref())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}

