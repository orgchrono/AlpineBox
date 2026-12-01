use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use btv_schema::{
    load_board, load_profiles, load_toml, validate_all, validate_sources, BoardSpec, ProfileSpec,
    ResolvedPlan, RuntimeState, SourcesManifest, UserConfig,
};

#[derive(Debug, Clone)]
pub struct AppContext {
    pub root: PathBuf,
    pub config_path: PathBuf,
    pub config: UserConfig,
    pub board: BoardSpec,
    pub profiles: Vec<ProfileSpec>,
    pub sources: SourcesManifest,
    pub plan: ResolvedPlan,
    pub state_path: PathBuf,
    pub state: RuntimeState,
}

impl AppContext {
    pub fn load(root_opt: Option<&Path>, config_opt: Option<&Path>) -> Result<Self> {
        let root = resolve_repo_root(root_opt)?;
        let config_path = resolve_config_path(&root, config_opt)?;
        let config: UserConfig = load_toml(&config_path)
            .with_context(|| format!("Failed to load config '{}'", config_path.display()))?;
        let board = load_board(&root.join("boards"), &config.board)
            .with_context(|| format!("Failed to load board '{}'", config.board))?;
        let profiles = load_profiles(&root.join("profiles"), &config.profiles)
            .with_context(|| "Failed to load profiles")?;
        let sources: SourcesManifest = load_toml(&root.join("sources.toml"))
            .with_context(|| "Failed to load sources.toml")?;

        validate_all(&config, &board, &profiles)
            .map_err(|e| anyhow::anyhow!("SSOT validation failed: {e}"))?;
        validate_sources(&sources)
            .map_err(|e| anyhow::anyhow!("SSOT sources.toml validation failed: {e}"))?;

        let plan = ResolvedPlan::resolve(&config, &board, &profiles);
        let state_path = root.join(".btv").join("state.json");
        let state = load_state(&state_path);

        Ok(Self {
            root,
            config_path,
            config,
            board,
            profiles,
            sources,
            plan,
            state_path,
            state,
        })
    }

    pub fn save_state(&self) -> Result<()> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(&self.state)?;
        fs::write(&self.state_path, body + "\n")?;
        Ok(())
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join(".btv").join("logs")
    }
}

pub fn resolve_repo_root(root_opt: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = root_opt {
        if is_repo_root(p) {
            return Ok(p.to_path_buf());
        }
        bail!("Directory '{}' does not contain boards/, profiles/, and assets/", p.display());
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors() {
            candidates.push(anc.to_path_buf());
        }
    }
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors() {
            candidates.push(anc.to_path_buf());
        }
    }

    for cand in candidates {
        if is_repo_root(&cand) {
            return Ok(cand);
        }
    }
    bail!("Could not locate AlpineBox repository root (expected boards/, profiles/, assets/)");
}

fn is_repo_root(p: &Path) -> bool {
    p.join("boards").is_dir() && p.join("profiles").is_dir() && p.join("assets").is_dir()
}

fn resolve_config_path(root: &Path, config_opt: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = config_opt {
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            let cwd_p = env::current_dir()?.join(p);
            if cwd_p.exists() {
                cwd_p
            } else {
                root.join(p)
            }
        };
        if !joined.is_file() {
            bail!("Config file not found: '{}'", joined.display());
        }
        return Ok(joined);
    }

    let user_cfg = root.join("btv.toml");
    if user_cfg.is_file() {
        return Ok(user_cfg);
    }
    let example_cfg = root.join("btv.example.toml");
    if example_cfg.is_file() {
        return Ok(example_cfg);
    }
    bail!("Neither btv.toml nor btv.example.toml found in '{}'", root.display());
}

fn load_state(path: &Path) -> RuntimeState {
    if let Ok(raw) = fs::read_to_string(path)
        && let Ok(st) = serde_json::from_str::<RuntimeState>(&raw)
    {
        return st;
    }
    RuntimeState::default()
}
