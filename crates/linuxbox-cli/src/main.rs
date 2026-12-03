use std::env;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};

use linuxbox_cli::builder_cmd::{run_build_with_options, run_flash, BuildOptions, BuildTarget, RunnerKind};
use linuxbox_cli::context::AppContext;
use linuxbox_cli::discover::discover_box;
use linuxbox_cli::dtb::extract_dtbs_from_image;
use linuxbox_cli::init_cmd::{run_init, InitOptions};
use linuxbox_cli::leds::{handle_leds, LedsAction};
use linuxbox_cli::logs::capture_logs;
use linuxbox_cli::ota::run_ota;
use linuxbox_cli::pipeline::{run_pipeline, PipelineOptions, PipelineStage};
use linuxbox_cli::sources_cmd::{run_sources, SourcesAction};
use linuxbox_cli::board_probe::{handle_board, BoardAction};
use linuxbox_cli::ir_cmd::{handle_ir, IrAction};
use linuxbox_cli::screen::{run_screen, ScreenMode};
use linuxbox_cli::ssh::{resolve_ssh_target, run_interactive_ssh};
use linuxbox_cli::stage::render_to_dir;
use linuxbox_cli::test_suite::{run_ssh_tests, TestSuiteKind};
use linuxbox_cli::tui::run_tui;
use linuxbox_cli::uart::run_uart_monitor;
use linuxbox_schema::export_json_schemas;

#[derive(Debug, Parser)]
#[command(name = "linuxbox", version, about = "LinuxBox — CLI multiplataforma SSOT para TV Box RK322x")]
pub struct Cli {
    /// Diretorio raiz do repositorio (boards/, profiles/, editions/, remotes/, assets/)
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    /// Caminho para o arquivo de configuracao do usuario (padrao: linuxbox.toml ou linuxbox.example.toml)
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
    /// Gera um linuxbox.toml inicial validado detectando chave SSH local
    Init {
        #[arg(long, default_value = "fusion")]
        edition: String,
        #[arg(long, default_value = "btv-e9-xt-mx5")]
        board: String,
        #[arg(long)]
        remote: Option<String>,
        #[arg(long, value_delimiter = ',', default_values_t = ["base-desktop".to_string(), "hub-sala".to_string(), "linuxtv".to_string()])]
        profiles: Vec<String>,
        #[arg(long, default_value = "box")]
        user: String,
        #[arg(long, default_value = "box")]
        hostname: String,
        #[arg(long)]
        ssh_pubkey: Option<String>,
        #[arg(long)]
        ssh_password: Option<String>,
        #[arg(long, default_value = "standard")]
        led_preset: String,
        #[arg(long, default_value = "linuxbox.toml")]
        out: PathBuf,
        #[arg(long)]
        force: bool,
    },
    /// Valida linuxbox.toml, edicao, placa, controle IR, perfis OpenRC e manifesto de fontes
    Validate,
    /// Lista, testa conectividade ou baixa fontes upstream configuradas em sources.toml
    Sources {
        #[command(subcommand)]
        action: Option<SourcesAction>,
    },
    /// Operacoes sobre JSON Schemas SSOT
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },
    /// Materializa assets/, configs SSOT (runtime.env, leds.conf, ir-actions.json, overlay DTS) e build-plan.json
    Render {
        #[arg(long, default_value = ".linuxbox/stage")]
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
    /// Captura logs completos da Box (dmesg, OpenRC, DRM, /tmp/linuxbox-browser.log, LEDs)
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
        #[arg(long, default_value = ".linuxbox/extracted_dtb")]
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
        #[arg(long)]
        rootfs_cache: Option<PathBuf>,
        #[arg(long)]
        uboot_fdt: bool,
        #[arg(long)]
        compress: bool,
    },
    /// Grava imagem na eMMC via rkdeveloptool (Linux nativo ou WSL2/usbipd no Windows)
    Flash {
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Captura screenshot atual da Box (Kodi GBM, DRM framebuffer, X11 ou OBS)
    Screen {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, value_enum, default_value_t = ScreenMode::Auto)]
        mode: ScreenMode,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        obs_url: Option<String>,
    },
    /// Captura, lista e audita mapeamentos dual-mode IR (LinuxTV vs PCBox)
    Ir {
        #[command(subcommand)]
        action: IrAction,
    },
    /// Lista placas SSOT ou coleta hardware scaffold via SSH para nova placa
    Board {
        #[command(subcommand)]
        action: BoardAction,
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

#[inline(never)]
fn with_ctx<F>(root_opt: Option<&Path>, cfg_opt: Option<&Path>, f: F) -> Result<()>
where
    F: FnOnce(&mut AppContext) -> Result<()>,
{
    let mut ctx = AppContext::load(root_opt, cfg_opt)?;
    f(&mut ctx)
}

#[inline(never)]
fn dispatch(cmd: Commands, root_opt: Option<&Path>, cfg_opt: Option<&Path>) -> Result<()> {
    match cmd {
        Commands::Tui => {
            if !std::io::stdout().is_terminal() {
                Cli::command().print_help()?;
                println!();
                return Ok(());
            }
            run_tui(root_opt, cfg_opt)?;
        }
        Commands::Init {
            edition,
            board,
            remote,
            profiles,
            user,
            hostname,
            ssh_pubkey,
            ssh_password,
            led_preset,
            out,
            force,
        } => {
            let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
            let opts = InitOptions {
                edition,
                board,
                remote,
                profiles,
                user,
                hostname,
                ssh_pubkey,
                ssh_password,
                led_preset,
                out,
                force,
            };
            let _ = run_init(&root, &opts)?;
        }
        Commands::Validate => with_ctx(root_opt, cfg_opt, |ctx| {
            println!(
                "[OK] Config '{}' | Edicao '{}' | Placa '{}' ({}, {}MB RAM) | Perfis: {} | LEDs: {}",
                ctx.config_path.display(),
                ctx.plan.effective_edition_id(),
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
            Ok(())
        })?,
        Commands::Sources { action } => with_ctx(root_opt, cfg_opt, |ctx| {
            run_sources(ctx, action)
        })?,
        Commands::Schema { action } => match action {
            SchemaAction::Export { out } => {
                let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
                let target = if out.is_absolute() { out } else { root.join(out) };
                let files = export_json_schemas(&target)?;
                for f in files {
                    println!("[schema] {}", f.display());
                }
            }
        },
        Commands::Render { out } => with_ctx(root_opt, cfg_opt, |ctx| {
            let target = if out.is_absolute() { out } else { ctx.root.join(&out) };
            render_to_dir(ctx, &target)?;
            println!("[render] SSOT e assets materializados em '{}'", target.display());
            Ok(())
        })?,
        Commands::Discover { subnet } => with_ctx(root_opt, cfg_opt, |ctx| {
            let _ = discover_box(ctx, subnet.as_deref())?;
            Ok(())
        })?,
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
        } => with_ctx(root_opt, cfg_opt, |ctx| {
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
            let _ = run_pipeline(ctx, &opts)?;
            Ok(())
        })?,
        Commands::Ota { host, dry_run, out } => with_ctx(root_opt, cfg_opt, |ctx| {
            run_ota(ctx, host.as_deref(), dry_run, out.as_deref())
        })?,
        Commands::Ssh { host } => with_ctx(root_opt, cfg_opt, |ctx| {
            let ip = resolve_ssh_target(host.as_deref(), &ctx.config.device, &ctx.state.last_discovered_ip);
            run_interactive_ssh(&ip, &ctx.config.device, None)
        })?,
        Commands::Logs { host, out } => with_ctx(root_opt, cfg_opt, |ctx| {
            let _ = capture_logs(ctx, host.as_deref(), out.as_deref())?;
            Ok(())
        })?,
        Commands::Test {
            host,
            suite,
            json,
            out,
        } => with_ctx(root_opt, cfg_opt, |ctx| {
            let _ = run_ssh_tests(ctx, host.as_deref(), suite, json, out.as_deref())?;
            Ok(())
        })?,
        Commands::Leds { action } => with_ctx(root_opt, cfg_opt, |ctx| {
            handle_leds(ctx, action)
        })?,
        Commands::Uart { port, baud } => with_ctx(root_opt, cfg_opt, |ctx| {
            run_uart_monitor(ctx, port.as_deref(), baud)
        })?,
        Commands::ExtractDtb { image, out, max } => {
            let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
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
            rootfs_cache,
            uboot_fdt,
            compress,
        } => with_ctx(root_opt, cfg_opt, |ctx| {
            let opts = BuildOptions {
                rootfs_cache,
                uboot_fdt,
                compress,
            };
            run_build_with_options(ctx, target, runner, base_image.as_deref(), &opts)
        })?,
        Commands::Flash { image } => with_ctx(root_opt, cfg_opt, |ctx| {
            run_flash(ctx, image.as_deref())
        })?,
        Commands::Screen {
            host,
            mode,
            out,
            obs_url,
        } => with_ctx(root_opt, cfg_opt, |ctx| {
            run_screen(
                ctx,
                host.as_deref(),
                mode,
                out.as_deref(),
                obs_url.as_deref(),
            )?;
            Ok(())
        })?,
        Commands::Ir { action } => {
            with_ctx(root_opt, cfg_opt, |ctx| handle_ir(ctx, action))?
        }
        Commands::Board { action } => {
            with_ctx(root_opt, cfg_opt, |ctx| handle_board(ctx, action))?
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    if env::var("LINUXBOX_ASKPASS_ACTIVE").as_deref() == Ok("1")
        || env::var("BTV_ASKPASS_ACTIVE").as_deref() == Ok("1")
    {
        if let Ok(secret) = env::var("LINUXBOX_ASKPASS_SECRET").or_else(|_| env::var("BTV_ASKPASS_SECRET")) {
            println!("{secret}");
        }
        return Ok(());
    }

    let cli = Cli::parse();

    if cli.internal_askpass {
        if let Ok(secret) = env::var("LINUXBOX_ASKPASS_SECRET").or_else(|_| env::var("BTV_ASKPASS_SECRET")) {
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

    dispatch(cmd, root_opt, cfg_opt)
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
