use std::fs;
use std::time::Instant;

use anyhow::{bail, Result};
use linuxbox_schema::{validate_all, DeviceConfig};
use chrono::Utc;
use clap::ValueEnum;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ota::{
    compute_stage_manifest, create_remote_snapshot, diff_manifests, fetch_remote_manifest,
    rollback_remote_backup, run_ota_with_options, ManifestDiff, OtaOptions,
};
use crate::ssh::{resolve_ssh_target, run_ssh_command};
use crate::stage::render_to_dir;
use crate::test_suite::{run_ssh_tests_with_options, SshTestReport, TestSuiteKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum PipelineStage {
    Preflight,
    Stage,
    Plan,
    Snapshot,
    Apply,
    Verify,
    Commit,
}

impl PipelineStage {
    pub const ALL: [PipelineStage; 7] = [
        Self::Preflight,
        Self::Stage,
        Self::Plan,
        Self::Snapshot,
        Self::Apply,
        Self::Verify,
        Self::Commit,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::Preflight => 1,
            Self::Stage => 2,
            Self::Plan => 3,
            Self::Snapshot => 4,
            Self::Apply => 5,
            Self::Verify => 6,
            Self::Commit => 7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Preflight => "Preflight SSOT & SSH",
            Self::Stage => "Stage & Manifest SHA-256",
            Self::Plan => "Plan & Diff vs Box",
            Self::Snapshot => "Lock & Backup Snapshot",
            Self::Apply => "Apply OTA Bundle",
            Self::Verify => "Verify Gate (linuxbox test)",
            Self::Commit => "Commit State",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PipelineOptions {
    pub host: Option<String>,
    pub plan_only: bool,
    pub skip_packages: bool,
    pub skip_tests: bool,
    pub no_rollback: bool,
    pub force_x_restart: bool,
    pub suite: TestSuiteKind,
    pub from: PipelineStage,
    pub to: PipelineStage,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            host: None,
            plan_only: false,
            skip_packages: false,
            skip_tests: false,
            no_rollback: false,
            force_x_restart: false,
            suite: TestSuiteKind::All,
            from: PipelineStage::Preflight,
            to: PipelineStage::Commit,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StageStart(PipelineStage),
    StageLog(PipelineStage, String),
    StageOk(PipelineStage, u64, String),
    StageFail(PipelineStage, u64, String),
    StageSkipped(PipelineStage, String),
}

#[derive(Debug, Clone, Default)]
pub struct PipelineSummary {
    pub host: String,
    pub manifest_sha256: String,
    pub diff: ManifestDiff,
    pub backup_path: Option<String>,
    pub test_passed: usize,
    pub test_failed: usize,
    pub rolled_back: bool,
    pub report: Option<SshTestReport>,
}

fn should_run(stage: PipelineStage, opts: &PipelineOptions) -> bool {
    stage >= opts.from && stage <= opts.to
}

fn run_sudo_ssh_command(host: &str, cfg: &DeviceConfig, script: &str) -> Result<std::process::Output> {
    let cmd = if cfg.user == "root" {
        script.to_string()
    } else {
        let pw = cfg.ssh_password.replace('\'', "'\\''");
        format!("printf '%s\\n' '{pw}' | sudo -S sh -c '{}'", script.replace('\'', "'\\''"))
    };
    run_ssh_command(host, cfg, &cmd)
}

fn query_remote_active_mode(host: &str, cfg: &DeviceConfig) -> Option<String> {
    let cmd = "if [ -x /usr/local/bin/mode-switch ]; then /usr/local/bin/mode-switch status 2>/dev/null; elif [ -x /usr/local/bin/btv-mode-switch ]; then /usr/local/bin/btv-mode-switch status 2>/dev/null; fi";
    let out = run_ssh_command(host, cfg, cmd).ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    txt.lines()
        .find_map(|ln| ln.strip_prefix("active_mode="))
        .map(|v| match v.trim() {
            "desktop" => "pcbox".to_string(),
            other => other.to_string(),
        })
}

fn switch_remote_mode(host: &str, cfg: &DeviceConfig, target: &str) -> Result<()> {
    let norm_target = if target == "desktop" { "pcbox" } else { target };
    let legacy_target = if norm_target == "pcbox" { "desktop" } else { norm_target };
    let switch_cmd = format!(
        "if [ -x /usr/local/bin/mode-switch ]; then /usr/local/bin/mode-switch {norm_target}; else /usr/local/bin/btv-mode-switch {legacy_target}; fi"
    );
    let out = run_sudo_ssh_command(host, cfg, &switch_cmd)?;
    if !out.status.success() {
        bail!(
            "Falha ao alternar modo da Box para '{norm_target}': {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if norm_target == "pcbox" {
        let wait_sh = concat!(
            "i=0; while [ \"$i\" -lt 35 ]; do ",
            "if pgrep -x Xorg >/dev/null 2>&1 && pgrep -x e16 >/dev/null 2>&1 && ! pgrep -x kodi-gbm >/dev/null 2>&1 && ! pgrep -x kodi.bin >/dev/null 2>&1; then ",
            "echo DESK_OK; exit 0; ",
            "fi; sleep 1; i=$((i+1)); done; exit 1"
        );
        let w = run_ssh_command(host, cfg, wait_sh)?;
        if !w.status.success() || !String::from_utf8_lossy(&w.stdout).contains("DESK_OK") {
            bail!("PCBox (Xorg + E16) nao subiu em 35s apos sair do modo linuxtv");
        }
    } else if norm_target == "linuxtv" {
        let wait_sh = concat!(
            "i=0; while [ \"$i\" -lt 25 ]; do ",
            "if ! pgrep -x Xorg >/dev/null 2>&1 && (pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1); then ",
            "echo LTV_OK; exit 0; ",
            "fi; sleep 1; i=$((i+1)); done; exit 0"
        );
        let _ = run_ssh_command(host, cfg, wait_sh);
    }
    Ok(())
}

pub fn run_pipeline_with_callback<F>(
    ctx: &mut AppContext,
    opts: &PipelineOptions,
    mut on_event: F,
) -> Result<PipelineSummary>
where
    F: FnMut(PipelineEvent),
{
    let mut summary = PipelineSummary::default();
    let mut host = match opts.host.as_deref() {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip),
    };

    // [1/7] Preflight
    let stage = PipelineStage::Preflight;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        if let Err(e) = validate_all(&ctx.config, &ctx.board, &ctx.profiles) {
            let msg = format!("SSOT validation failed: {e}");
            on_event(PipelineEvent::StageFail(stage, t0.elapsed().as_millis() as u64, msg.clone()));
            bail!("{msg}");
        }
        if opts.host.as_deref().map(str::trim).unwrap_or("").is_empty()
            && let Ok((found_opt, disc_logs)) = discover_box_with_options(ctx, None, true)
        {
            for line in disc_logs {
                on_event(PipelineEvent::StageLog(stage, line));
            }
            if let Some(found) = found_opt {
                host = found;
            }
        }
        let ping = run_ssh_command(&host, &ctx.config.device, "echo LINUXBOX_SSH_OK");
        let ssh_ok = matches!(&ping, Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).contains("LINUXBOX_SSH_OK"));
        if !ssh_ok {
            let msg = format!("SSH unreachable for {}@{host}", ctx.config.device.user);
            on_event(PipelineEvent::StageFail(stage, t0.elapsed().as_millis() as u64, msg.clone()));
            bail!("{msg}");
        }
        summary.host = host.clone();
        on_event(PipelineEvent::StageOk(
            stage,
            t0.elapsed().as_millis() as u64,
            format!("SSOT valid | SSH ok ({host})"),
        ));
    } else {
        summary.host = host.clone();
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    // [2/7] Stage & Manifest
    let stage = PipelineStage::Stage;
    let stage_dir = ctx.root.join(&linuxbox_schema::DEFAULTS.paths.stage_relpath);
    let local_manifest = if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        if std::env::var_os("LINUXBOX_SKIP_DAEMON_BUILD").is_none() {
            match crate::daemon_build::build_daemon_for_arch(&ctx.root, &ctx.board.arch) {
                Ok(bin_path) => {
                    let bytes = fs::metadata(&bin_path).map(|m| m.len()).unwrap_or(0);
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!(
                            "native linuxbox-daemon ({}) ready: {} bytes",
                            ctx.board.arch, bytes
                        ),
                    ));
                }
                Err(err) => {
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!(
                            "[warn] native linuxbox-daemon build skipped ({err}); falling back to Python daemons"
                        ),
                    ));
                }
            }
        }
        render_to_dir(ctx, &stage_dir)?;
        let mf = compute_stage_manifest(ctx, &stage_dir.join("rootfs"))?;
        fs::write(
            stage_dir
                .join("rootfs")
                .join(linuxbox_schema::DEFAULTS.paths.manifest_json.trim_start_matches('/')),
            serde_json::to_string_pretty(&mf)? + "\n",
        )?;
        summary.manifest_sha256 = mf.manifest_sha256.clone();
        on_event(PipelineEvent::StageOk(
            stage,
            t0.elapsed().as_millis() as u64,
            format!(
                "{} files staged | sha256={}",
                mf.files.len(),
                &mf.manifest_sha256[..12]
            ),
        ));
        Some(mf)
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
        None
    };

    // [3/7] Plan / Diff
    let stage = PipelineStage::Plan;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        let local_mf = match local_manifest {
            Some(ref m) => m.clone(),
            None => {
                render_to_dir(ctx, &stage_dir)?;
                compute_stage_manifest(ctx, &stage_dir.join("rootfs"))?
            }
        };
        let remote_mf = fetch_remote_manifest(&host, &ctx.config.device);
        let diff = diff_manifests(remote_mf.as_ref(), &local_mf);
        summary.manifest_sha256 = local_mf.manifest_sha256.clone();
        for p in &diff.added {
            on_event(PipelineEvent::StageLog(stage, format!("+ add {p}")));
        }
        for p in &diff.modified {
            on_event(PipelineEvent::StageLog(stage, format!("~ mod {p}")));
        }
        let info = format!(
            "added={} modified={} unchanged={} x11_changed={}",
            diff.added.len(),
            diff.modified.len(),
            diff.unchanged,
            diff.x11_changed
        );
        summary.diff = diff;
        on_event(PipelineEvent::StageOk(stage, t0.elapsed().as_millis() as u64, info));
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    if opts.plan_only {
        for s in [
            PipelineStage::Snapshot,
            PipelineStage::Apply,
            PipelineStage::Verify,
            PipelineStage::Commit,
        ] {
            on_event(PipelineEvent::StageSkipped(s, "--plan dry-run".into()));
        }
        return Ok(summary);
    }

    // [4/7] Lock & Snapshot
    let stage = PipelineStage::Snapshot;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        match create_remote_snapshot(&host, &ctx.config.device) {
            Ok(bp) => {
                let msg = bp
                    .as_deref()
                    .map(|p| format!("backup={p}"))
                    .unwrap_or_else(|| "no prior files to snapshot".to_string());
                summary.backup_path = bp;
                on_event(PipelineEvent::StageOk(stage, t0.elapsed().as_millis() as u64, msg));
            }
            Err(e) => {
                let msg = format!("{e}");
                on_event(PipelineEvent::StageFail(stage, t0.elapsed().as_millis() as u64, msg.clone()));
                bail!("{msg}");
            }
        }
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    // [5/7] Apply
    let stage = PipelineStage::Apply;
    let mut prior_mode: Option<String> = None;
    let mut temporarily_left_linuxtv = false;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        prior_mode = query_remote_active_mode(&host, &ctx.config.device);
        if prior_mode.as_deref() == Some("linuxtv") && opts.suite != TestSuiteKind::Linuxtv {
            on_event(PipelineEvent::StageLog(
                stage,
                "Box em modo LinuxTV; alternando temporariamente para PCBox para Apply + Verify Gate...".into(),
            ));
            switch_remote_mode(&host, &ctx.config.device, "pcbox")?;
            temporarily_left_linuxtv = true;
        }
        let ota_opts = OtaOptions {
            skip_packages: opts.skip_packages,
            backup: summary.backup_path.is_none(),
            force_x_restart: opts.force_x_restart,
        };
        match run_ota_with_options(ctx, Some(&host), false, None, &ota_opts, true) {
            Ok(res) => {
                if summary.backup_path.is_none() {
                    summary.backup_path = res.backup_path;
                }
                for line in res.stdout.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        on_event(PipelineEvent::StageLog(stage, trimmed.to_string()));
                    }
                }
                if res.stdout.contains("Reiniciando sessao PCBox (X11)")
                    || res.stdout.contains("Reiniciando sessao X11")
                {
                    on_event(PipelineEvent::StageLog(
                        stage,
                        "Aguardando 5s para tty1/X11 estabilizar apos reinicio...".into(),
                    ));
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
                on_event(PipelineEvent::StageOk(
                    stage,
                    t0.elapsed().as_millis() as u64,
                    format!("applied to {host}"),
                ));
            }
            Err(e) => {
                let msg = format!("{e}");
                on_event(PipelineEvent::StageFail(stage, t0.elapsed().as_millis() as u64, msg.clone()));
                if !opts.no_rollback
                    && let Some(ref bp) = summary.backup_path
                {
                    on_event(PipelineEvent::StageLog(stage, format!("Running rollback from {bp}...")));
                    if rollback_remote_backup(&host, &ctx.config.device, bp).is_ok() {
                        summary.rolled_back = true;
                        on_event(PipelineEvent::StageLog(stage, "Rollback completed cleanly".into()));
                    }
                }
                bail!("{msg}");
            }
        }
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    // [6/7] Verify Gate
    let stage = PipelineStage::Verify;
    if should_run(stage, opts) && !opts.skip_tests {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        match run_ssh_tests_with_options(ctx, Some(&host), opts.suite, false, None, true) {
            Ok(rep) => {
                for c in &rep.checks {
                    let tag = if c.passed { "PASS" } else { "FAIL" };
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!("[{tag}] {}::{} ({}ms) {}", c.suite, c.name, c.duration_ms, c.detail),
                    ));
                }
                summary.test_passed = rep.passed;
                summary.test_failed = rep.failed;
                let info = format!("{}/{} checks PASS", rep.passed, rep.passed + rep.failed);
                summary.report = Some(rep);
                on_event(PipelineEvent::StageOk(stage, t0.elapsed().as_millis() as u64, info));
            }
            Err(e) => {
                let msg = format!("{e}");
                on_event(PipelineEvent::StageFail(stage, t0.elapsed().as_millis() as u64, msg.clone()));
                if !opts.no_rollback
                    && let Some(ref bp) = summary.backup_path
                {
                    on_event(PipelineEvent::StageLog(stage, format!("Verify failed; rolling back {bp}...")));
                    if rollback_remote_backup(&host, &ctx.config.device, bp).is_ok() {
                        summary.rolled_back = true;
                        on_event(PipelineEvent::StageLog(stage, "Rollback completed cleanly".into()));
                    }
                }
                bail!("{msg}");
            }
        }
    } else {
        let reason = if opts.skip_tests { "--skip-tests" } else { "out of --from/--to range" };
        on_event(PipelineEvent::StageSkipped(stage, reason.into()));
    }

    // [7/7] Commit State
    let stage = PipelineStage::Commit;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        ctx.state.last_discovered_ip = host.clone();
        ctx.state.last_board = ctx.board.id.clone();
        ctx.state.last_ota_at = Utc::now().to_rfc3339();
        if !summary.manifest_sha256.is_empty() {
            ctx.state.last_manifest_sha256 = summary.manifest_sha256.clone();
        }
        ctx.save_state()?;
        let short = if summary.manifest_sha256.len() >= 12 {
            &summary.manifest_sha256[..12]
        } else {
            &summary.manifest_sha256
        };
        on_event(PipelineEvent::StageOk(
            stage,
            t0.elapsed().as_millis() as u64,
            format!("state committed (manifest={short})"),
        ));
        if !summary.rolled_back && temporarily_left_linuxtv && prior_mode.as_deref() == Some("linuxtv") {
            on_event(PipelineEvent::StageLog(
                stage,
                "Restaurando modo LinuxTV ativo antes do deploy...".into(),
            ));
            let _ = switch_remote_mode(&host, &ctx.config.device, "linuxtv");
        }
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    Ok(summary)
}

pub fn run_pipeline(ctx: &mut AppContext, opts: &PipelineOptions) -> Result<PipelineSummary> {
    let summary = run_pipeline_with_callback(ctx, opts, |ev| match ev {
        PipelineEvent::StageStart(s) => {
            println!("[{}/7] {}...", s.index(), s.label());
        }
        PipelineEvent::StageLog(_, msg) => {
            println!("      {msg}");
        }
        PipelineEvent::StageOk(s, ms, info) => {
            println!("[{}/7] {} [OK {}ms] -> {info}", s.index(), s.label(), ms);
        }
        PipelineEvent::StageFail(s, ms, err) => {
            eprintln!("[{}/7] {} [FAIL {}ms] -> {err}", s.index(), s.label(), ms);
        }
        PipelineEvent::StageSkipped(s, reason) => {
            println!("[{}/7] {} [SKIP] ({reason})", s.index(), s.label());
        }
    })?;
    if !opts.plan_only {
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliDeployFinished,
                &[("host", &summary.host)],
            )
        );
    }
    Ok(summary)
}
