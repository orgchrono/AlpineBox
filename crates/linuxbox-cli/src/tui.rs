use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use linuxbox_schema::{export_json_schemas, validate_all};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::{Frame, Terminal};

use crate::builder_cmd::{run_build, run_flash, BuildTarget, RunnerKind};
use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::leds::{handle_leds_capture, LedsAction};
use crate::logs::capture_logs_with_options;
use crate::pipeline::{
    run_pipeline_with_callback, PipelineEvent, PipelineOptions, PipelineStage, PipelineSummary,
};
use crate::ssh::{resolve_ssh_target, run_interactive_ssh};
use crate::stage::render_to_dir;
use crate::test_suite::{run_ssh_tests_with_options, SshTestReport, TestSuiteKind};
use crate::uart::run_uart_monitor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabKind {
    Pipeline,
    Tests,
    Leds,
    Config,
    Tools,
}

impl TabKind {
    const ALL: [TabKind; 5] = [
        TabKind::Pipeline,
        TabKind::Tests,
        TabKind::Leds,
        TabKind::Config,
        TabKind::Tools,
    ];

    fn index(self) -> usize {
        match self {
            Self::Pipeline => 0,
            Self::Tests => 1,
            Self::Leds => 2,
            Self::Config => 3,
            Self::Tools => 4,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Pipeline => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabPipeline),
            Self::Tests => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabTests),
            Self::Leds => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabLeds),
            Self::Config => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabConfig),
            Self::Tools => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabTools),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageStatus {
    Pending,
    Running,
    Ok(u64),
    Fail(u64),
    Skip,
}

#[derive(Debug, Clone)]
struct StageRow {
    stage: PipelineStage,
    status: StageStatus,
    detail: String,
}

enum WorkerMsg {
    PipelineEv(PipelineEvent),
    PipelineDone(Box<AppContext>, Result<PipelineSummary, String>),
    TestDone(Box<AppContext>, Result<SshTestReport, String>),
    BgDone(Box<AppContext>, Result<Vec<String>, String>),
}

struct TermGuard;

impl Drop for TermGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

fn init_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut term = Terminal::new(backend)?;
    term.clear()?;
    Ok(term)
}

fn suspend_and_run<F>(term: &mut Terminal<CrosstermBackend<io::Stdout>>, op: F) -> Result<()>
where
    F: FnOnce() -> Result<()>,
{
    disable_raw_mode()?;
    execute!(term.backend_mut(), LeaveAlternateScreen)?;
    term.show_cursor()?;

    let res = op();
    if let Err(ref e) = res {
        eprintln!("\n[erro] {e}");
    }
    print!("\nPressione Enter para retornar a TUI LinuxBox...");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);

    enable_raw_mode()?;
    execute!(term.backend_mut(), EnterAlternateScreen)?;
    term.hide_cursor()?;
    term.clear()?;
    res
}

struct TuiApp {
    ctx: AppContext,
    tab: TabKind,
    list_idx: usize,
    skip_packages: bool,
    verify_gate: bool,
    backup_rollback: bool,
    stages: Vec<StageRow>,
    last_report: Option<SshTestReport>,
    logs: Vec<String>,
    log_scroll: u16,
    busy: bool,
    busy_label: String,
    spinner: usize,
    rx: Option<Receiver<WorkerMsg>>,
}

impl TuiApp {
    fn new(ctx: AppContext) -> Self {
        let stages = PipelineStage::ALL
            .iter()
            .map(|&s| StageRow {
                stage: s,
                status: StageStatus::Pending,
                detail: String::new(),
            })
            .collect();
        let mut logs = vec![format!(
            "LinuxBox TUI v{} pronta | Edicao={} | Placa={} | Audio={} | IP={}",
            env!("CARGO_PKG_VERSION"),
            ctx.plan.effective_edition_id(),
            ctx.board.id,
            ctx.config.desktop.audio_output.as_str(),
            if ctx.state.last_discovered_ip.is_empty() {
                "(nao descoberto)"
            } else {
                &ctx.state.last_discovered_ip
            }
        )];
        if !ctx.state.last_manifest_sha256.is_empty() {
            logs.push(format!(
                "Ultimo manifest aplicado: {} ({})",
                &ctx.state.last_manifest_sha256[..ctx.state.last_manifest_sha256.len().min(12)],
                ctx.state.last_ota_at
            ));
        }
        Self {
            ctx,
            tab: TabKind::Pipeline,
            list_idx: 0,
            skip_packages: false,
            verify_gate: true,
            backup_rollback: true,
            stages,
            last_report: None,
            logs,
            log_scroll: 0,
            busy: false,
            busy_label: String::new(),
            spinner: 0,
            rx: None,
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 400 {
            let drain = self.logs.len() - 400;
            self.logs.drain(0..drain);
        }
        self.log_scroll = self.logs.len().saturating_sub(14) as u16;
    }

    fn tab_items(&self) -> Vec<String> {
        match self.tab {
            TabKind::Pipeline => vec![
                "Executar Deploy Completo [1/7 -> 7/7] (Enter / r)".into(),
                "Executar Plan / Diff Dry-Run (p)".into(),
                format!(
                    "[{}] --skip-packages (deploy rapido sem apk)",
                    if self.skip_packages { "x" } else { " " }
                ),
                format!(
                    "[{}] Verify Gate (linuxbox test apos apply)",
                    if self.verify_gate { "x" } else { " " }
                ),
                format!(
                    "[{}] Backup + Rollback automatico",
                    if self.backup_rollback { "x" } else { " " }
                ),
            ],
            TabKind::Tests => vec![
                "Executar Suite: ALL (system + desktop + services + leds)".into(),
                "Executar Suite: SYSTEM".into(),
                "Executar Suite: DESKTOP".into(),
                "Executar Suite: SERVICES".into(),
                "Executar Suite: LEDS (readback debugfs)".into(),
            ],
            TabKind::Leds => {
                let mut items: Vec<String> = self
                    .ctx
                    .board
                    .led_states
                    .iter()
                    .map(|s| {
                        let clr = if s.color.is_empty() {
                            s.name.as_str()
                        } else {
                            s.color.as_str()
                        };
                        format!("Aplicar estado: [{}] {} ({clr})", s.group.as_str(), s.name)
                    })
                    .collect();
                items.push("Semantico: online (verde solido)".into());
                items.push("Semantico: busy (lima)".into());
                items.push("Semantico: warning (laranja / erro)".into());
                items.push("Semantico: standby (vermelho fraco)".into());
                items.push("Semantico: shutdown (vermelho forte)".into());
                items.push("Semantico: night (apaga tudo)".into());
                items.push("Inspecionar pinos livres (poda pinmux + barramento)".into());
                items.push("Pre-triagem eletrica de GPIOs (electrical-probe)".into());
                items.push("Executar Test-Cycle visual (1.5s)".into());
                items.push("Calibrar somente janela NET (rapido, preserva Power)".into());
                items.push("Calibrador Tri-State completo (grava no SSOT)".into());
                items.push("Status atual dos LEDs".into());
                items
            }
            TabKind::Config => vec![
                "Validar SSOT completo (linuxbox validate)".into(),
                "Exportar JSON Schemas (schemas/)".into(),
                "Materializar Stage (.linuxbox/stage)".into(),
            ],
            TabKind::Tools => vec![
                "Descobrir Box na rede (Discover SSH)".into(),
                "Capturar Diagnostico Completo (linuxbox logs)".into(),
                "Abrir Terminal SSH Interativo".into(),
                "Abrir Monitor Serial UART (115200)".into(),
                "Montar Imagem Linux (linuxbox build --target fusion)".into(),
                "Gravar Imagem USB / Instrucoes Flash".into(),
            ],
        }
    }

    fn clamp_idx(&mut self) {
        let len = self.tab_items().len();
        if len == 0 {
            self.list_idx = 0;
        } else if self.list_idx >= len {
            self.list_idx = len - 1;
        }
    }

    fn reset_stages(&mut self) {
        for s in &mut self.stages {
            s.status = StageStatus::Pending;
            s.detail.clear();
        }
    }

    fn start_pipeline(&mut self, plan_only: bool) {
        if self.busy {
            return;
        }
        self.reset_stages();
        self.busy = true;
        self.busy_label = if plan_only {
            "Plan / Diff".into()
        } else {
            "Pipeline Deploy".into()
        };
        let opts = PipelineOptions {
            host: None,
            plan_only,
            skip_packages: self.skip_packages,
            skip_tests: !self.verify_gate,
            no_rollback: !self.backup_rollback,
            force_x_restart: false,
            suite: TestSuiteKind::All,
            from: PipelineStage::Preflight,
            to: PipelineStage::Commit,
        };
        let mut ctx_clone = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.push_log(format!(">>> Iniciando {}...", self.busy_label));
        thread::spawn(move || {
            let res = run_pipeline_with_callback(&mut ctx_clone, &opts, |ev| {
                let _ = tx.send(WorkerMsg::PipelineEv(ev));
            });
            let mapped = res.map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::PipelineDone(Box::new(ctx_clone), mapped));
        });
    }

    fn start_tests(&mut self, suite: TestSuiteKind) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.busy_label = format!("linuxbox test ({})", suite.as_str());
        let mut ctx_clone = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.push_log(format!(">>> Executando testes SSH ({})...", suite.as_str()));
        thread::spawn(move || {
            let res = run_ssh_tests_with_options(&mut ctx_clone, None, suite, false, None, true)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::TestDone(Box::new(ctx_clone), res));
        });
    }

    fn start_bg_task<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce(&mut AppContext) -> Result<Vec<String>> + Send + 'static,
    {
        if self.busy {
            return;
        }
        self.busy = true;
        self.busy_label = label.to_string();
        let mut ctx_clone = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.push_log(format!(">>> Executando {label}..."));
        thread::spawn(move || {
            let res = f(&mut ctx_clone).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::BgDone(Box::new(ctx_clone), res));
        });
    }

    fn poll_worker(&mut self) {
        let mut clear_rx = false;
        let mut msgs = Vec::new();
        if let Some(ref rx) = self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                WorkerMsg::PipelineEv(ev) => match ev {
                    PipelineEvent::StageStart(s) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Running;
                        }
                        self.push_log(format!("[{}/7] {}...", s.index(), s.label()));
                    }
                    PipelineEvent::StageLog(_, line) => {
                        self.push_log(format!("  {line}"));
                    }
                    PipelineEvent::StageOk(s, ms, info) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Ok(ms);
                            row.detail = info.clone();
                        }
                        self.push_log(format!("[{}/7] {} [OK {}ms] {info}", s.index(), s.label(), ms));
                    }
                    PipelineEvent::StageFail(s, ms, err) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Fail(ms);
                            row.detail = err.clone();
                        }
                        self.push_log(format!("[{}/7] {} [FAIL {}ms] {err}", s.index(), s.label(), ms));
                    }
                    PipelineEvent::StageSkipped(s, reason) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Skip;
                            row.detail = reason.clone();
                        }
                    }
                },
                WorkerMsg::PipelineDone(new_ctx, Ok(summary)) => {
                    self.ctx = *new_ctx;
                    if let Some(rep) = summary.report {
                        self.last_report = Some(rep);
                    }
                    self.push_log("[OK] Pipeline finalizada");
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
                WorkerMsg::PipelineDone(new_ctx, Err(e)) => {
                    self.ctx = *new_ctx;
                    self.push_log(format!("[ERRO] Pipeline: {e}"));
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
                WorkerMsg::TestDone(new_ctx, Ok(rep)) => {
                    self.ctx = *new_ctx;
                    for c in &rep.checks {
                        let tag = if c.passed { "PASS" } else { "FAIL" };
                        self.push_log(format!(
                            "[{tag}] {}::{} ({}ms) {}",
                            c.suite, c.name, c.duration_ms, c.detail
                        ));
                    }
                    self.push_log(format!(
                        "[OK] Testes: {} PASS, {} FAIL",
                        rep.passed, rep.failed
                    ));
                    self.last_report = Some(rep);
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
                WorkerMsg::TestDone(new_ctx, Err(e)) => {
                    self.ctx = *new_ctx;
                    self.push_log(format!("[ERRO] Teste: {e}"));
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
                WorkerMsg::BgDone(new_ctx, Ok(lines)) => {
                    self.ctx = *new_ctx;
                    for line in lines {
                        if !line.trim().is_empty() {
                            self.push_log(line);
                        }
                    }
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
                WorkerMsg::BgDone(new_ctx, Err(e)) => {
                    self.ctx = *new_ctx;
                    self.push_log(format!("[ERRO] {e}"));
                    self.busy = false;
                    self.busy_label.clear();
                    clear_rx = true;
                }
            }
        }
        if clear_rx {
            self.rx = None;
        }
    }

    fn activate_selected(
        &mut self,
        term: &mut Terminal<CrosstermBackend<io::Stdout>>,
        toggle_only: bool,
    ) -> Result<()> {
        if self.busy {
            self.push_log("Aguarde a tarefa em andamento concluir.");
            return Ok(());
        }
        match self.tab {
            TabKind::Pipeline => match self.list_idx {
                0 if !toggle_only => self.start_pipeline(false),
                1 if !toggle_only => self.start_pipeline(true),
                2 => self.skip_packages = !self.skip_packages,
                3 => self.verify_gate = !self.verify_gate,
                4 => self.backup_rollback = !self.backup_rollback,
                _ => {}
            },
            TabKind::Tests => {
                if !toggle_only {
                    let suite = match self.list_idx {
                        0 => TestSuiteKind::All,
                        1 => TestSuiteKind::System,
                        2 => TestSuiteKind::Desktop,
                        3 => TestSuiteKind::Services,
                        _ => TestSuiteKind::Leds,
                    };
                    self.start_tests(suite);
                }
            }
            TabKind::Leds if !toggle_only => {
                let state_len = self.ctx.board.led_states.len();
                if self.list_idx < state_len {
                    let name = self.ctx.board.led_states[self.list_idx].name.clone();
                    self.start_bg_task(&format!("LED state {name}"), move |ctx| {
                        let out = handle_leds_capture(
                            ctx,
                            LedsAction::State { host: None, name: name.clone() },
                            true,
                        )?;
                        Ok(capture_or_fallback(out, format!("[OK] LED aplicado: {name}")))
                    });
                } else {
                    const SEMANTIC_ROLES: [&str; 6] =
                        ["online", "busy", "warning", "standby", "shutdown", "night"];
                    let tail_idx = self.list_idx - state_len;
                    if let Some(&sem_role) = SEMANTIC_ROLES.get(tail_idx) {
                        let role = sem_role.to_string();
                        self.start_bg_task(&format!("LED semantico {role}"), move |ctx| {
                            let out = handle_leds_capture(
                                ctx,
                                LedsAction::Semantic {
                                    host: None,
                                    role: role.clone(),
                                },
                                true,
                            )?;
                            Ok(capture_or_fallback(
                                out,
                                format!("[OK] Papel semantico aplicado: {role}"),
                            ))
                        });
                    } else {
                        match tail_idx - SEMANTIC_ROLES.len() {
                            0 => self.start_bg_task("linuxbox leds inspect", |ctx| {
                                let out = handle_leds_capture(
                                    ctx,
                                    LedsAction::Inspect { host: None, json: false },
                                    true,
                                )?;
                                Ok(capture_or_fallback(out, "[OK] Inspecao pinmux finalizada"))
                            }),
                            1 => self.start_bg_task("linuxbox leds electrical-probe", |ctx| {
                                let out = handle_leds_capture(
                                    ctx,
                                    LedsAction::ElectricalProbe {
                                        host: None,
                                        all_free: false,
                                        json: false,
                                    },
                                    true,
                                )?;
                                Ok(capture_or_fallback(out, "[OK] Pre-triagem eletrica concluida"))
                            }),
                            2 => self.start_bg_task("linuxbox leds test-cycle", |ctx| {
                                let out = handle_leds_capture(
                                    ctx,
                                    LedsAction::TestCycle {
                                        host: None,
                                        delay: 1.5,
                                        group: "all".into(),
                                    },
                                    true,
                                )?;
                                Ok(capture_or_fallback(out, "[OK] Test-cycle concluido"))
                            }),
                            3 => {
                                let res = suspend_and_run(term, || {
                                    handle_leds_capture(
                                        &mut self.ctx,
                                        LedsAction::Calibrate {
                                            host: None,
                                            all_free: false,
                                            binary: false,
                                            window: "net".into(),
                                            pins: None,
                                            camera: None,
                                            settle_ms: 350,
                                            apply_board: true,
                                            out: None,
                                        },
                                        false,
                                    )
                                    .map(|_| ())
                                });
                                res?;
                                if let Ok(reloaded) = AppContext::load(
                                    Some(&self.ctx.root),
                                    Some(&self.ctx.config_path),
                                ) {
                                    self.ctx = reloaded;
                                }
                                self.push_log("[OK] Calibracao NET concluida e SSOT atualizado.");
                            }
                            4 => {
                                let res = suspend_and_run(term, || {
                                    handle_leds_capture(
                                        &mut self.ctx,
                                        LedsAction::Calibrate {
                                            host: None,
                                            all_free: false,
                                            binary: false,
                                            window: "all".into(),
                                            pins: None,
                                            camera: None,
                                            settle_ms: 350,
                                            apply_board: true,
                                            out: None,
                                        },
                                        false,
                                    )
                                    .map(|_| ())
                                });
                                res?;
                                if let Ok(reloaded) = AppContext::load(
                                    Some(&self.ctx.root),
                                    Some(&self.ctx.config_path),
                                ) {
                                    self.ctx = reloaded;
                                }
                                self.push_log("[OK] Calibracao concluida e SSOT atualizado.");
                            }
                            _ => self.start_bg_task("linuxbox leds status", |ctx| {
                                let out = handle_leds_capture(
                                    ctx,
                                    LedsAction::Status { host: None },
                                    true,
                                )?;
                                Ok(capture_or_fallback(out, "[OK] Status dos LEDs consultado"))
                            }),
                        }
                    }
                }
            }
            TabKind::Config if !toggle_only => match self.list_idx {
                0 => {
                    let res = validate_all(&self.ctx.config, &self.ctx.board, &self.ctx.profiles);
                    match res {
                        Ok(()) => self.push_log(format!(
                            "[OK] SSOT valido: placa={} audio={} leds={}",
                            self.ctx.board.id,
                            self.ctx.config.desktop.audio_output.as_str(),
                            self.ctx.board.leds.len()
                        )),
                        Err(e) => self.push_log(format!("[ERRO] SSOT invalido: {e}")),
                    }
                }
                1 => {
                    let out = self.ctx.root.join("schemas");
                    match export_json_schemas(&out) {
                        Ok(files) => self.push_log(format!("[OK] {} schemas exportados em {}", files.len(), out.display())),
                        Err(e) => self.push_log(format!("[ERRO] Schema export: {e}")),
                    }
                }
                _ => {
                    let out = self.ctx.root.join(".linuxbox/stage");
                    match render_to_dir(&self.ctx, &out) {
                        Ok(()) => self.push_log(format!("[OK] Stage atualizado em {}", out.display())),
                        Err(e) => self.push_log(format!("[ERRO] Stage: {e}")),
                    }
                }
            },
            TabKind::Tools if !toggle_only => match self.list_idx {
                0 => self.start_bg_task("Discover SSH", |ctx| {
                    let (found, mut lines) = discover_box_with_options(ctx, None, true)?;
                    lines.push(match found {
                        Some(ip) => format!("[OK] Box encontrada em {ip}"),
                        None => "[aviso] Nenhuma Box encontrada na sub-rede".into(),
                    });
                    Ok(lines)
                }),
                1 => self.start_bg_task("Capturar logs", |ctx| {
                    let (_p, lines) = capture_logs_with_options(ctx, None, None, true)?;
                    Ok(lines)
                }),
                2 => {
                    let ip = resolve_ssh_target(
                        None,
                        &self.ctx.config.device,
                        &self.ctx.state.last_discovered_ip,
                    );
                    let cfg = &self.ctx.config.device;
                    suspend_and_run(term, || run_interactive_ssh(&ip, cfg, None))?;
                    self.push_log(format!("Sessao SSH encerrada ({ip})."));
                }
                3 => {
                    let ctx = &self.ctx;
                    suspend_and_run(term, || run_uart_monitor(ctx, None, 115200))?;
                    self.push_log("Monitor UART encerrado.");
                }
                4 => {
                    let ctx = &self.ctx;
                    suspend_and_run(term, || run_build(ctx, BuildTarget::Fusion, RunnerKind::Auto, None, false))?;
                    self.push_log("Build Linux finalizado.");
                }
                _ => {
                    let ctx = &self.ctx;
                    suspend_and_run(term, || run_flash(ctx, None))?;
                }
            },
            _ => {}
        }
        Ok(())
    }
}

fn capture_or_fallback(out: String, fallback: impl Into<String>) -> Vec<String> {
    let lines: Vec<String> = out
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    if lines.is_empty() {
        vec![fallback.into()]
    } else {
        lines
    }
}

fn render_ui(f: &mut Frame, app: &TuiApp) {
    let root_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(2),
        ])
        .split(f.area());

    let ip_disp = if app.ctx.state.last_discovered_ip.is_empty() {
        "N/A"
    } else {
        &app.ctx.state.last_discovered_ip
    };
    let test_disp = if app.ctx.state.last_test_at.is_empty() {
        "n/a".to_string()
    } else {
        format!("{}/{} OK", app.ctx.state.last_test_passed, app.ctx.state.last_test_passed + app.ctx.state.last_test_failed)
    };
    let mf_disp = if app.ctx.state.last_manifest_sha256.len() >= 8 {
        &app.ctx.state.last_manifest_sha256[..8]
    } else {
        "-"
    };
    let spin_chars = ["|", "/", "-", "\\"];
    let status_badge = if app.busy {
        format!(" [{} {}]", spin_chars[app.spinner % 4], app.busy_label)
    } else {
        " [IDLE]".into()
    };

    let status_line = linuxbox_i18n::tf(
        linuxbox_i18n::MsgKey::TuiHeaderStatus,
        &[
            ("board", &app.ctx.board.id),
            ("audio", app.ctx.config.desktop.audio_output.as_str()),
            ("ip", ip_disp),
            ("manifest", mf_disp),
            ("tests", &test_disp),
        ],
    );
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" LinuxBox v{} ", env!("CARGO_PKG_VERSION")),
            Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw(status_line),
        Span::styled(
            status_badge,
            Style::default().fg(if app.busy { Color::Yellow } else { Color::Green }),
        ),
    ]))
    .block(Block::default().borders(Borders::ALL).title("Status"));
    f.render_widget(header, root_chunks[0]);

    let titles: Vec<Line> = TabKind::ALL.iter().map(|t| Line::from(t.title())).collect();
    let tabs = Tabs::new(titles)
        .select(app.tab.index())
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelTabs)),
        )
        .highlight_style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));
    f.render_widget(tabs, root_chunks[1]);

    let body_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
        .split(root_chunks[2]);

    render_left_pane(f, body_chunks[0], app);
    render_right_pane(f, body_chunks[1], app);

    let footer = Paragraph::new(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiFooterBar))
        .style(Style::default().fg(Color::DarkGray));
    f.render_widget(footer, root_chunks[3]);
}

fn render_left_pane(f: &mut Frame, area: Rect, app: &TuiApp) {
    let items: Vec<ListItem> = app
        .tab_items()
        .into_iter()
        .map(|s| ListItem::new(Line::from(s)))
        .collect();
    let mut state = ListState::default().with_selected(Some(app.list_idx));
    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(app.tab.title()))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    f.render_stateful_widget(list, area, &mut state);
}

fn render_right_pane(f: &mut Frame, area: Rect, app: &TuiApp) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(10), Constraint::Min(6)])
        .split(area);

    let top_widget = match app.tab {
        TabKind::Tests => {
            let lines: Vec<Line> = if let Some(ref rep) = app.last_report {
                rep.checks
                    .iter()
                    .map(|c| {
                        let color = if c.passed { Color::Green } else { Color::Red };
                        let tag = if c.passed { "PASS" } else { "FAIL" };
                        Line::from(vec![
                            Span::styled(format!("[{tag}] "), Style::default().fg(color).add_modifier(Modifier::BOLD)),
                            Span::raw(format!("{:8} {:24} {}ms", c.suite, c.name, c.duration_ms)),
                        ])
                    })
                    .collect()
            } else {
                vec![Line::from(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiSshHint))]
            };
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelSshResults)),
                )
                .wrap(Wrap { trim: true })
        }
        TabKind::Config => {
            let lines = vec![
                Line::from(format!("Board: {} ({}, {}MB RAM)", app.ctx.board.id, app.ctx.board.soc, app.ctx.board.ram_mb)),
                Line::from(format!("Profiles: {}", app.ctx.config.profiles.join(", "))),
                Line::from(format!("Audio: {} | Xorg: {}", app.ctx.config.desktop.audio_output.as_str(), app.ctx.plan.xorg_driver.as_str())),
                Line::from(format!("zRAM: {}MB ({}) | Swappiness: {}", app.ctx.plan.zram_mb, app.ctx.plan.zram_algo, app.ctx.plan.swappiness)),
                Line::from(format!("LEDs: {} | States: {} | Protected: {}", app.ctx.board.leds.len(), app.ctx.board.led_states.len(), app.ctx.board.protected_gpios.len())),
                Line::from(format!("Maskrom ADC destructive: {}", app.ctx.board.buttons.allow_destructive_maskrom)),
            ];
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelSsot)),
                )
                .wrap(Wrap { trim: true })
        }
        _ => {
            let lines: Vec<Line> = app
                .stages
                .iter()
                .map(|r| {
                    let (tag, col) = match r.status {
                        StageStatus::Pending => ("WAIT ", Color::DarkGray),
                        StageStatus::Running => ("RUN  ", Color::Yellow),
                        StageStatus::Ok(ms) => {
                            return Line::from(vec![
                                Span::styled(format!("[OK {ms:>4}ms] "), Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
                                Span::raw(format!("[{}/7] {}  {}", r.stage.index(), r.stage.label(), r.detail)),
                            ]);
                        }
                        StageStatus::Fail(ms) => {
                            return Line::from(vec![
                                Span::styled(format!("[FAIL {ms}ms] "), Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
                                Span::raw(format!("[{}/7] {}  {}", r.stage.index(), r.stage.label(), r.detail)),
                            ]);
                        }
                        StageStatus::Skip => ("SKIP ", Color::DarkGray),
                    };
                    Line::from(vec![
                        Span::styled(format!("[{tag}] "), Style::default().fg(col)),
                        Span::raw(format!("[{}/7] {}  {}", r.stage.index(), r.stage.label(), r.detail)),
                    ])
                })
                .collect();
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelPipeline)),
                )
                .wrap(Wrap { trim: true })
        }
    };
    f.render_widget(top_widget, split[0]);

    let log_lines: Vec<Line> = app.logs.iter().map(|l| Line::from(l.as_str())).collect();
    let logs = Paragraph::new(log_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelLogs)),
        )
        .wrap(Wrap { trim: false })
        .scroll((app.log_scroll, 0));
    f.render_widget(logs, split[1]);
}

pub fn run_tui(root_opt: Option<&Path>, config_opt: Option<&Path>) -> Result<()> {
    let ctx = AppContext::load(root_opt, config_opt)?;
    let _guard = TermGuard;
    let mut term = init_terminal()?;
    let mut app = TuiApp::new(ctx);
    let mut last_tick = Instant::now();

    loop {
        app.poll_worker();
        term.draw(|f| render_ui(f, &app))?;

        let timeout = Duration::from_millis(80);
        if event::poll(timeout)?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                break;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => {
                    if app.busy {
                        app.push_log("Tarefa em execucao — aguarde concluir ou use Ctrl+C.");
                    } else {
                        break;
                    }
                }
                KeyCode::Tab => {
                    let next = (app.tab.index() + 1) % TabKind::ALL.len();
                    app.tab = TabKind::ALL[next];
                    app.list_idx = 0;
                }
                KeyCode::BackTab => {
                    let prev = (app.tab.index() + TabKind::ALL.len() - 1) % TabKind::ALL.len();
                    app.tab = TabKind::ALL[prev];
                    app.list_idx = 0;
                }
                KeyCode::Char('1') => { app.tab = TabKind::Pipeline; app.list_idx = 0; }
                KeyCode::Char('2') => { app.tab = TabKind::Tests; app.list_idx = 0; }
                KeyCode::Char('3') => { app.tab = TabKind::Leds; app.list_idx = 0; }
                KeyCode::Char('4') => { app.tab = TabKind::Config; app.list_idx = 0; }
                KeyCode::Char('5') => { app.tab = TabKind::Tools; app.list_idx = 0; }
                KeyCode::Up | KeyCode::Char('k') => {
                    if app.list_idx > 0 {
                        app.list_idx -= 1;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let len = app.tab_items().len();
                    if app.list_idx + 1 < len {
                        app.list_idx += 1;
                    }
                }
                KeyCode::Char(' ') => app.activate_selected(&mut term, true)?,
                KeyCode::Enter | KeyCode::Char('r') => app.activate_selected(&mut term, false)?,
                KeyCode::Char('p') if app.tab == TabKind::Pipeline => app.start_pipeline(true),
                KeyCode::PageUp | KeyCode::Char('[') => {
                    app.log_scroll = app.log_scroll.saturating_sub(5);
                }
                KeyCode::PageDown | KeyCode::Char(']') => {
                    app.log_scroll = app.log_scroll.saturating_add(5);
                }
                _ => {}
            }
            app.clamp_idx();
        }
        if last_tick.elapsed() >= Duration::from_millis(120) {
            app.spinner = app.spinner.wrapping_add(1);
            last_tick = Instant::now();
        }
    }
    Ok(())
}
