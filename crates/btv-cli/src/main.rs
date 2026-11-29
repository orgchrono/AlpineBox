use std::env;
use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};

use btv_cli::builder_cmd::{run_build, run_flash, BuildTarget, RunnerKind};
use btv_cli::context::AppContext;
use btv_cli::discover::discover_box;
use btv_cli::dtb::extract_dtbs_from_image;
use btv_cli::leds::{handle_leds, LedsAction};
use btv_cli::logs::capture_logs;
use btv_cli::ota::run_ota;
use btv_cli::pipeline::{run_pipeline, PipelineOptions, PipelineStage};
use btv_cli::ssh::{resolve_ssh_target, run_interactive_ssh};
use btv_cli::stage::render_to_dir;
use btv_cli::test_suite::{run_ssh_tests, TestSuiteKind};
use btv_cli::tui::run_tui;
use btv_cli::uart::run_uart_monitor;
use btv_schema::export_json_schemas;

#[derive(Debug, Parser)]
#[command(name = "btv", version, about = "AlpineBox — CLI multiplataforma SSOT para TV Box RK322x / BTV E9")]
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
    /// Abre dashboard TUI interativo (ratatui)
    Tui,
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
    /// Executa pipeline sequencial deterministica (Preflight -> Stage -> Plan -> Snapshot -> Apply -> Verify -> Commit)
    #[command(visible_alias = "pipeline")]
    Deploy {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, visible_alias = "dry-run")]
        plan: bool,
        #[arg(long)]
        skip_packages: bool,
        #[arg(long)]
        skip_tests: bool,
        #[arg(long)]
        no_rollback: bool,
        #[arg(long)]
        force_x_restart: bool,
        #[arg(long, value_enum, default_value_t = TestSuiteKind::All)]
        suite: TestSuiteKind,
        #[arg(long, value_enum, default_value_t = PipelineStage::Preflight)]
        from: PipelineStage,
        #[arg(long, value_enum, default_value_t = PipelineStage::Commit)]
        to: PipelineStage,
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
        if !std::io::stdout().is_terminal() {
            Cli::command().print_help()?;
            println!();
            return Ok(());
        }
        return run_tui(root_opt, cfg_opt);
    };

    match cmd {
        Commands::Tui => {
            if !std::io::stdout().is_terminal() {
                Cli::command().print_help()?;
                println!();
                return Ok(());
            }
            run_tui(root_opt, cfg_opt)?;
        }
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
        Commands::Deploy {
            host,
            plan,
            skip_packages,
            skip_tests,
            no_rollback,
            force_x_restart,
            suite,
            from,
            to,
        } => {
            let mut ctx = AppContext::load(root_opt, cfg_opt)?;
            let opts = PipelineOptions {
                host,
                plan_only: plan,
                skip_packages,
                skip_tests,
                no_rollback,
                force_x_restart,
                suite,
                from,
                to,
            };
            let _ = run_pipeline(&mut ctx, &opts)?;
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
