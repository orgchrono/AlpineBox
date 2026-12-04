use std::env;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};

use linuxbox_cli::builder_cmd::{run_build_with_options, run_flash, BuildOptions, BuildTarget, RunnerKind};
use linuxbox_cli::context::AppContext;
use linuxbox_cli::daemon_build::{build_daemon_for_arch, musl_target_for_arch};
use linuxbox_cli::discover::discover_box;
use linuxbox_cli::dtb::extract_dtbs_from_image;
use linuxbox_cli::init_cmd::{run_init, InitOptions};
use linuxbox_cli::leds::{handle_leds, LedsAction};
use linuxbox_cli::logs::capture_logs;
use linuxbox_cli::ota::run_ota;
use linuxbox_cli::pipeline::{run_pipeline, PipelineOptions, PipelineStage};
use linuxbox_cli::sources_cmd::{run_sources, SourcesAction};
use linuxbox_cli::board_probe::{handle_board, handle_dev, BoardAction, DevAction};
use linuxbox_cli::ir_cmd::{handle_ir, IrAction};
use linuxbox_cli::screen::{run_screen, ScreenMode};
use linuxbox_cli::ssh::{resolve_ssh_target, run_interactive_ssh};
use linuxbox_cli::stage::render_to_dir;
use linuxbox_cli::test_suite::{run_ssh_tests, TestSuiteKind};
use linuxbox_cli::tui::run_tui;
use linuxbox_cli::uart::run_uart_monitor;
use linuxbox_i18n::{detect_locale, set_locale, tf, MsgKey};
use linuxbox_schema::{export_json_schemas, DEFAULTS};

#[derive(Debug, Parser)]
#[command(name = "linuxbox", version, about = "LinuxBox — Multi-platform SSOT CLI for RK322x TV Box")]
pub struct Cli {
    /// Repository root directory (boards/, profiles/, editions/, remotes/, assets/)
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    /// Path to user config file (default: linuxbox.toml or linuxbox.example.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// CLI/TUI language override (en-US, pt-BR, es-ES)
    #[arg(long, global = true)]
    pub lang: Option<String>,

    /// Internal multiplatform SSH_ASKPASS mode
    #[arg(long, hide = true)]
    pub internal_askpass: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Open interactive TUI dashboard (ratatui)
    Tui,
    /// Generate validated initial config TOML detecting local SSH key
    Init {
        #[arg(long)]
        edition: Option<String>,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        remote: Option<String>,
        #[arg(long, value_delimiter = ',')]
        profiles: Option<Vec<String>>,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        hostname: Option<String>,
        #[arg(long)]
        ssh_pubkey: Option<String>,
        #[arg(long)]
        ssh_password: Option<String>,
        #[arg(long)]
        led_preset: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
    /// Validate user config, edition, board, IR remote, OpenRC profiles, and sources
    Validate,
    /// List, probe connectivity, or download upstream sources declared in sources.toml
    Sources {
        #[command(subcommand)]
        action: Option<SourcesAction>,
    },
    /// Export SSOT JSON Schemas
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },
    /// Materialize assets/, SSOT configs (runtime.env, leds.conf, ir-actions.json, overlay DTS) and build-plan.json
    Render {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Discover LinuxBox on LAN via mDNS/hostname and parallel SSH port probe
    Discover {
        #[arg(long)]
        subnet: Option<String>,
    },
    /// Run sequential deterministic deployment pipeline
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
    /// Stream and apply OTA update via single SSH connection
    Ota {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Open interactive SSH shell on device
    Ssh {
        #[arg(long)]
        host: Option<String>,
    },
    /// Capture full diagnostic logs from device
    Logs {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run automated E2E QA suite over SSH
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
    /// LED control, Tri-State calibration, pinmux pruning, and Device Tree Overlay
    Leds {
        #[command(subcommand)]
        action: LedsAction,
    },
    /// Cross-platform UART serial monitor
    Uart {
        #[arg(long)]
        port: Option<String>,
        #[arg(long, default_value_t = 115200)]
        baud: u32,
    },
    /// Extract DTBs (0xd00dfeed) and hardware map from raw images
    ExtractDtb {
        image: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = 16)]
        max: usize,
    },
    /// Build bootable firmware image (native, WSL2, or Docker)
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
    /// Flash image onto eMMC via rkdeveloptool
    Flash {
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Capture live screenshot from device (Kodi GBM, DRM framebuffer, X11, or OBS)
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
    /// Capture, inspect, and audit dual-mode IR mappings
    Ir {
        #[command(subcommand)]
        action: IrAction,
    },
    /// List SSOT boards or probe hardware scaffold via SSH
    Board {
        #[command(subcommand)]
        action: BoardAction,
    },
    /// Manage Developer Mode, intra-box ARM probe, and custom IR export over SSH
    Dev {
        #[command(subcommand)]
        action: DevAction,
    },
    /// Cross-compile static native linuxbox-daemon binary for target board arch
    BuildDaemon {
        #[arg(long)]
        arch: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum SchemaAction {
    /// Export JSON Schemas for editor validation/autocomplete
    Export {
        #[arg(long, default_value = "schemas")]
        out: PathBuf,
    },
}

#[inline(never)]
fn with_ctx<F>(
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
    f: F,
) -> Result<()>
where
    F: FnOnce(&mut AppContext) -> Result<()>,
{
    let mut ctx = AppContext::load(root_opt, cfg_opt)?;
    let has_explicit_lang = cli_lang.is_some()
        || env::var("LINUXBOX_LANG")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
    if !has_explicit_lang {
        set_locale(detect_locale(
            None,
            Some(&ctx.config.desktop.locale),
            &DEFAULTS.defaults.lang,
        ));
    }
    f(&mut ctx)
}

#[inline(never)]
fn dispatch(
    cmd: Commands,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
) -> Result<()> {
    match cmd {
        Commands::Tui => {
            if !std::io::stdout().is_terminal() {
                Cli::command().print_help()?;
                println!();
                return Ok(());
            }
            with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
                let _ = ctx;
                Ok(())
            })?;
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
            let defaults = InitOptions::default();
            let opts = InitOptions {
                edition: edition.unwrap_or(defaults.edition),
                board: board.unwrap_or(defaults.board),
                remote,
                profiles: profiles.unwrap_or(defaults.profiles),
                user: user.unwrap_or(defaults.user),
                hostname: hostname.unwrap_or(defaults.hostname),
                ssh_pubkey,
                ssh_password,
                led_preset: led_preset.unwrap_or(defaults.led_preset),
                out: out.unwrap_or(defaults.out),
                force,
            };
            let _ = run_init(&root, &opts)?;
        }
        Commands::Validate => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let profiles_str = ctx
                .profiles
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "{}",
                tf(
                    MsgKey::CliValidateOk,
                    &[
                        ("path", &ctx.config_path.display().to_string()),
                        ("edition", ctx.plan.effective_edition_id()),
                        ("board", &ctx.board.id),
                        ("soc", &ctx.board.soc),
                        ("ram_mb", &ctx.board.ram_mb.to_string()),
                        ("profiles", &profiles_str),
                        ("led_count", &ctx.board.leds.len().to_string()),
                    ],
                )
            );
            Ok(())
        })?,
        Commands::Sources { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_sources(ctx, action)
        })?,
        Commands::Schema { action } => match action {
            SchemaAction::Export { out } => {
                let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
                let target = if out.is_absolute() { out } else { root.join(out) };
                let files = export_json_schemas(&target)?;
                for f in files {
                    println!(
                        "{}",
                        tf(
                            MsgKey::CliSchemaWritten,
                            &[("path", &f.display().to_string())],
                        )
                    );
                }
            }
        },
        Commands::Render { out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let out_rel = out.unwrap_or_else(|| PathBuf::from(&DEFAULTS.paths.stage_relpath));
            let target = if out_rel.is_absolute() {
                out_rel
            } else {
                ctx.root.join(&out_rel)
            };
            render_to_dir(ctx, &target)?;
            println!(
                "{}",
                tf(
                    MsgKey::CliRenderDone,
                    &[("path", &target.display().to_string())],
                )
            );
            Ok(())
        })?,
        Commands::Discover { subnet } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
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
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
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
        Commands::Ota { host, dry_run, out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_ota(ctx, host.as_deref(), dry_run, out.as_deref())
        })?,
        Commands::Ssh { host } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let ip = resolve_ssh_target(host.as_deref(), &ctx.config.device, &ctx.state.last_discovered_ip);
            run_interactive_ssh(&ip, &ctx.config.device, None)
        })?,
        Commands::Logs { host, out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let _ = capture_logs(ctx, host.as_deref(), out.as_deref())?;
            Ok(())
        })?,
        Commands::Test {
            host,
            suite,
            json,
            out,
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let _ = run_ssh_tests(ctx, host.as_deref(), suite, json, out.as_deref())?;
            Ok(())
        })?,
        Commands::Leds { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            handle_leds(ctx, action)
        })?,
        Commands::Uart { port, baud } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_uart_monitor(ctx, port.as_deref(), baud)
        })?,
        Commands::ExtractDtb { image, out, max } => {
            let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
            let out_rel = out.unwrap_or_else(|| PathBuf::from(&DEFAULTS.paths.out_relpath).join("extracted_dtb"));
            let target = if out_rel.is_absolute() {
                out_rel
            } else {
                root.join(out_rel)
            };
            let (dtbs, rep) = extract_dtbs_from_image(&image, &target, max)?;
            println!(
                "{}",
                tf(
                    MsgKey::CliExtractDtbDone,
                    &[
                        ("count", &dtbs.len().to_string()),
                        ("out", &target.display().to_string()),
                        ("report", &rep.display().to_string()),
                    ],
                )
            );
        }
        Commands::Build {
            target,
            runner,
            base_image,
            rootfs_cache,
            uboot_fdt,
            compress,
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let opts = BuildOptions {
                rootfs_cache,
                uboot_fdt,
                compress,
            };
            run_build_with_options(ctx, target, runner, base_image.as_deref(), &opts)
        })?,
        Commands::Flash { image } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_flash(ctx, image.as_deref())
        })?,
        Commands::Screen {
            host,
            mode,
            out,
            obs_url,
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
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
            with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_ir(ctx, action))?
        }
        Commands::Board { action } => {
            with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_board(ctx, action))?
        }
        Commands::Dev { action } => {
            with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_dev(ctx, action))?
        }
        Commands::BuildDaemon { arch } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let target_arch = arch
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&ctx.board.arch);
            let triple = musl_target_for_arch(target_arch).ok_or_else(|| {
                anyhow::anyhow!(
                    "Unsupported target architecture '{target_arch}' for static linuxbox-daemon build"
                )
            })?;
            let bin_path = build_daemon_for_arch(&ctx.root, target_arch)?;
            let size = std::fs::metadata(&bin_path).map(|m| m.len()).unwrap_or(0);
            println!(
                "Built linuxbox-daemon ({triple}, {size} bytes): {}",
                bin_path.display()
            );
            Ok(())
        })?,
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

    set_locale(detect_locale(
        cli.lang.as_deref(),
        None,
        &DEFAULTS.defaults.lang,
    ));

    let root_opt = cli.root.as_deref();
    let cfg_opt = cli.config.as_deref();
    let cli_lang = cli.lang.as_deref();

    let Some(cmd) = cli.command else {
        if !std::io::stdout().is_terminal() {
            Cli::command().print_help()?;
            println!();
            return Ok(());
        }
        with_ctx(root_opt, cfg_opt, cli_lang, |_ctx| Ok(()))?;
        return run_tui(root_opt, cfg_opt);
    };

    dispatch(cmd, root_opt, cfg_opt, cli_lang)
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
