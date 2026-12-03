use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use btv_schema::ImageSource;
use clap::ValueEnum;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::context::AppContext;
use crate::stage::render_to_dir;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum BuildTarget {
    Fusion,
    Armbian,
    Libreelec,
}

impl BuildTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fusion => "fusion",
            Self::Armbian => "armbian",
            Self::Libreelec => "libreelec",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum RunnerKind {
    Auto,
    Native,
    Wsl,
    Docker,
}

fn command_exists(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn to_wsl_path(p: &Path) -> String {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let raw = abs.to_string_lossy();
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        let drive = (trimmed.as_bytes()[0] as char).to_ascii_lowercase();
        let rest = trimmed[2..].replace('\\', "/");
        format!("/mnt/{drive}{rest}")
    } else {
        trimmed.replace('\\', "/")
    }
}

pub fn compute_sha256(path: &Path) -> Result<String> {
    let mut f = File::open(path)
        .with_context(|| format!("Failed to open '{}' for SHA-256 check", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_sha256_if_configured(path: &Path, expected_hex: &str) -> Result<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Ok(());
    }
    let actual = compute_sha256(path)?;
    if actual != expected {
        bail!(
            "SHA-256 mismatch for '{}': expected {expected}, got {actual}",
            path.display()
        );
    }
    Ok(())
}

pub fn ensure_cached_download(
    cache_dir: &Path,
    filename: &str,
    url: &str,
    expected_sha256: &str,
) -> Result<PathBuf> {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        bail!("URL de download vazia para '{filename}'");
    }
    if filename.trim().is_empty()
        || filename.contains("..")
        || filename.contains('/')
        || filename.contains('\\')
    {
        bail!("Nome de arquivo invalido para cache: '{filename}'");
    }
    fs::create_dir_all(cache_dir)?;
    let dst = cache_dir.join(filename);
    if dst.is_file() {
        if expected_sha256.trim().is_empty() {
            println!("[cache] Usando arquivo em cache '{}'", dst.display());
            return Ok(dst);
        }
        if verify_sha256_if_configured(&dst, expected_sha256).is_ok() {
            println!("[cache] Cache SHA-256 validado: '{}'", dst.display());
            return Ok(dst);
        }
        let _ = fs::remove_file(&dst);
    }

    let tmp_part = cache_dir.join(format!("{filename}.part"));
    let _ = fs::remove_file(&tmp_part);
    println!("[download] Baixando '{filename}' de '{trimmed_url}'...");
    let status = Command::new("curl")
        .args(["-fSL", "--retry", "2", "--connect-timeout", "15", "-o"])
        .arg(&tmp_part)
        .arg(trimmed_url)
        .status()
        .context("Falha ao executar 'curl' para download em cache")?;
    if !status.success() {
        let _ = fs::remove_file(&tmp_part);
        bail!("Download falhou ({status}) para '{trimmed_url}'");
    }
    if let Err(e) = verify_sha256_if_configured(&tmp_part, expected_sha256) {
        let _ = fs::remove_file(&tmp_part);
        return Err(e);
    }
    fs::rename(&tmp_part, &dst)
        .with_context(|| format!("Falha ao mover '{}' para '{}'", tmp_part.display(), dst.display()))?;
    println!("[download] Verificado e salvo em '{}'", dst.display());
    Ok(dst)
}

fn is_signature_or_checksum_asset(name_lower: &str) -> bool {
    [".sha", ".sha256", ".asc", ".sig", ".torrent"]
        .iter()
        .any(|ext| name_lower.ends_with(ext))
}

pub fn resolve_github_release_asset(
    api_json: &str,
    required_substrings: &[String],
) -> Result<(String, String, String)> {
    let parsed: Value = serde_json::from_str(api_json)
        .context("Falha ao interpretar JSON da API de releases do GitHub")?;
    let releases: Vec<&Value> = match &parsed {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![&parsed],
        _ => bail!("Resposta inesperada da API de releases do GitHub (esperado array ou objeto)"),
    };

    let needles: Vec<String> = required_substrings
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if needles.is_empty() {
        bail!("asset_contains vazio ao resolver release do GitHub");
    }

    for release in releases {
        let Some(assets) = release.get("assets").and_then(Value::as_array) else {
            continue;
        };
        for asset in assets {
            let Some(name) = asset.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(dl_url) = asset.get("browser_download_url").and_then(Value::as_str) else {
                continue;
            };
            let name_lower = name.to_ascii_lowercase();
            if is_signature_or_checksum_asset(&name_lower) {
                continue;
            }
            if needles.iter().all(|n| name_lower.contains(n)) {
                let raw_digest = asset
                    .get("digest")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let sha256 = raw_digest
                    .strip_prefix("sha256:")
                    .unwrap_or(raw_digest)
                    .trim()
                    .to_ascii_lowercase();
                return Ok((name.to_string(), dl_url.to_string(), sha256));
            }
        }
    }

    bail!(
        "Nenhum asset encontrado na API do GitHub contendo: {}",
        required_substrings.join(", ")
    );
}

pub fn fetch_github_release_asset(
    api_url: &str,
    required_substrings: &[String],
) -> Result<(String, String, String)> {
    let trimmed = api_url.trim();
    if trimmed.is_empty() {
        bail!("releases_api_url vazia");
    }
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: AlpineBox-CLI",
            trimmed,
        ])
        .output()
        .with_context(|| format!("Falha ao consultar GitHub Releases API '{trimmed}'"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        bail!(
            "Consulta a API de releases '{}' falhou ({}): {}",
            trimmed,
            output.status,
            err.trim()
        );
    }
    let body = String::from_utf8(output.stdout)
        .context("Resposta da API de releases nao e UTF-8 valido")?;
    resolve_github_release_asset(&body, required_substrings)
}

pub fn resolve_image_source(
    cache_dir: &Path,
    img_src: &ImageSource,
    section_name: &str,
) -> Result<PathBuf> {
    let mut direct_err: Option<String> = None;
    if !img_src.url.trim().is_empty() {
        match ensure_cached_download(cache_dir, &img_src.filename, &img_src.url, &img_src.sha256) {
            Ok(path) => return Ok(path),
            Err(err) => direct_err = Some(err.to_string()),
        }
    }

    if !img_src.releases_api_url.trim().is_empty() && !img_src.asset_contains.is_empty() {
        println!(
            "[sources] Tentando resolver release oficial de '{}' via API {}...",
            section_name, img_src.releases_api_url
        );
        match fetch_github_release_asset(&img_src.releases_api_url, &img_src.asset_contains) {
            Ok((name, dl_url, digest)) => {
                match ensure_cached_download(cache_dir, &name, &dl_url, &digest) {
                    Ok(path) => return Ok(path),
                    Err(err) => {
                        direct_err = Some(format!(
                            "{}; fallback API '{name}' falhou: {err}",
                            direct_err.unwrap_or_else(|| "URL direta ausente".to_string())
                        ));
                    }
                }
            }
            Err(err) => {
                direct_err = Some(format!(
                    "{}; fallback API falhou: {err}",
                    direct_err.unwrap_or_else(|| "URL direta ausente".to_string())
                ));
            }
        }
    }

    let mut hints = Vec::new();
    if !img_src.page_url.trim().is_empty() {
        hints.push(format!("Pagina: {}", img_src.page_url.trim()));
    }
    if !img_src.releases_url.trim().is_empty() {
        hints.push(format!("Releases: {}", img_src.releases_url.trim()));
    }
    let hint_suffix = if hints.is_empty() {
        String::new()
    } else {
        format!(" ({})", hints.join(" | "))
    };
    let reason = direct_err.unwrap_or_else(|| format!("URL vazia em [images.{section_name}]"));
    bail!(
        "Nao foi possivel obter imagem base para '{section_name}': {reason}. \
Passe --base-image <caminho/para/imagem.img.xz> ou atualize [images.{section_name}] em sources.toml.{hint_suffix}"
    )
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn pick_wsl_distro_from_list(raw_bytes: &[u8]) -> Option<String> {
    let looks_utf16le = raw_bytes.starts_with(&[0xFF, 0xFE])
        || (raw_bytes.len() >= 4 && raw_bytes.len().is_multiple_of(2) && raw_bytes[1] == 0);
    let text = if looks_utf16le {
        let (pairs, _) = raw_bytes.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw_bytes).into_owned()
    };

    for raw_line in text.lines() {
        let trimmed = raw_line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0');
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "docker-desktop" || lower == "docker-desktop-data" {
            continue;
        }
        return Some(trimmed.to_string());
    }
    None
}

fn detect_wsl_linux_distro() -> Option<String> {
    let out = Command::new("wsl").args(["--list", "--quiet"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    pick_wsl_distro_from_list(&out.stdout)
}

fn wsl_bash_command(distro: Option<&str>, script: &str) -> Command {
    let mut cmd = Command::new("wsl");
    if let Some(d) = distro {
        cmd.args(["-d", d, "--"]);
    }
    cmd.args(["bash", "-lc", script]);
    cmd
}

pub fn run_build(
    ctx: &AppContext,
    target: BuildTarget,
    runner: RunnerKind,
    base_image: Option<&Path>,
    compress: bool,
) -> Result<()> {
    let (img_src, section_name) = match target {
        BuildTarget::Fusion | BuildTarget::Armbian => (&ctx.sources.images.armbian, "armbian"),
        BuildTarget::Libreelec => (&ctx.sources.images.libreelec, "libreelec"),
    };

    let cache_dir = ctx.root.join(".btv").join("cache");
    let resolved_base = match base_image {
        Some(img) => {
            if !img.is_file() {
                bail!("Imagem base nao encontrada em '{}'", img.display());
            }
            verify_sha256_if_configured(img, &img_src.sha256)?;
            img.to_path_buf()
        }
        None => resolve_image_source(&cache_dir, img_src, section_name)?,
    };

    let stage_dir = ctx.root.join(".btv").join("stage");
    render_to_dir(ctx, &stage_dir)?;
    println!("[build] Staging SSOT renderizado em '{}'", stage_dir.display());

    let effective_runner = match runner {
        RunnerKind::Auto => {
            if cfg!(target_os = "linux") {
                RunnerKind::Native
            } else if cfg!(windows) && command_exists("wsl") {
                RunnerKind::Wsl
            } else if command_exists("docker") {
                RunnerKind::Docker
            } else {
                bail!("Nenhum runner Linux disponivel (instale Docker ou WSL2 no Windows).");
            }
        }
        other => other,
    };

    let out_rel = ".btv/out/alpinebox-rockchip-rk322x.img";
    let mini_url = ctx.sources.alpine.minirootfs_url.trim();
    let mini_sha = ctx.sources.alpine.minirootfs_sha256.trim();
    let alp_mirror = ctx.sources.alpine.mirror.trim();
    let alp_branch = ctx.sources.alpine.branch.trim();

    match effective_runner {
        RunnerKind::Native => {
            if !cfg!(target_os = "linux") {
                bail!("Runner 'native' so pode ser usado em host Linux.");
            }
            let script = ctx.root.join("builder/build-image.sh");
            let mut cmd = Command::new("bash");
            cmd.arg(&script)
                .arg("--plan")
                .arg(stage_dir.join("build-plan.json"))
                .arg("--stage")
                .arg(&stage_dir)
                .arg("--target")
                .arg(target.as_str())
                .arg("--base-image")
                .arg(&resolved_base)
                .arg("--out")
                .arg(out_rel)
                .arg("--alpine-mirror")
                .arg(alp_mirror)
                .arg("--alpine-branch")
                .arg(alp_branch);
            if !mini_url.is_empty() {
                cmd.arg("--minirootfs-url").arg(mini_url);
            }
            if !mini_sha.is_empty() {
                cmd.arg("--minirootfs-sha256").arg(mini_sha);
            }
            if compress {
                cmd.arg("--compress");
            }
            let status = cmd.status().context("Failed to execute builder/build-image.sh")?;
            if !status.success() {
                bail!("build-image.sh failed with {status}");
            }
            let check_st = Command::new("bash")
                .arg(ctx.root.join("builder/check-image.sh"))
                .arg(ctx.root.join(out_rel))
                .status()
                .context("Failed to execute builder/check-image.sh")?;
            if !check_st.success() {
                bail!("check-image.sh failed with {check_st}");
            }
        }
        RunnerKind::Wsl => {
            let root_wsl = to_wsl_path(&ctx.root);
            let stage_wsl = format!("{root_wsl}/.btv/stage");
            let base_wsl = to_wsl_path(&resolved_base);
            let mut extra = format!(
                " --base-image {} --alpine-mirror {} --alpine-branch {}",
                sh_quote(&base_wsl),
                sh_quote(alp_mirror),
                sh_quote(alp_branch),
            );
            if !mini_url.is_empty() {
                extra.push_str(&format!(" --minirootfs-url {}", sh_quote(mini_url)));
            }
            if !mini_sha.is_empty() {
                extra.push_str(&format!(" --minirootfs-sha256 {}", sh_quote(mini_sha)));
            }
            if compress {
                extra.push_str(" --compress");
            }
            let wsl_cmd = format!(
                "cd {} && sudo bash builder/build-image.sh --plan {} --stage {} --target {} --out {}{} && sudo bash builder/check-image.sh {}",
                sh_quote(&root_wsl),
                sh_quote(&format!("{stage_wsl}/build-plan.json")),
                sh_quote(&stage_wsl),
                sh_quote(target.as_str()),
                sh_quote(out_rel),
                extra,
                sh_quote(out_rel),
            );
            let wsl_distro = detect_wsl_linux_distro();
            println!(
                "[build] Executando no WSL2 ({}): {wsl_cmd}",
                wsl_distro.as_deref().unwrap_or("default")
            );
            let status = wsl_bash_command(wsl_distro.as_deref(), &wsl_cmd)
                .status()
                .context("Failed to execute build inside WSL2")?;
            if !status.success() {
                bail!("WSL2 build failed with {status}");
            }
        }
        RunnerKind::Docker => {
            let img_tag = "alpinebox-builder:latest";
            let has_img = Command::new("docker")
                .args(["image", "inspect", img_tag])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !has_img {
                println!("[build] Construindo imagem Docker '{img_tag}'...");
                let st = Command::new("docker")
                    .args(["build", "-t", img_tag, "-f"])
                    .arg(ctx.root.join("builder/Dockerfile"))
                    .arg(&ctx.root)
                    .status()?;
                if !st.success() {
                    bail!("Failed to build docker builder image");
                }
            }
            let vol = format!("{}:/workspace", ctx.root.display());
            let base_in_container = match resolved_base.strip_prefix(&ctx.root) {
                Ok(rel) => format!("/workspace/{}", rel.to_string_lossy().replace('\\', "/")),
                Err(_) => resolved_base.to_string_lossy().replace('\\', "/"),
            };
            let mut build_cmd = format!(
                "bash builder/build-image.sh --plan .btv/stage/build-plan.json --stage .btv/stage --target {} --base-image {} --out {} --alpine-mirror {} --alpine-branch {}",
                sh_quote(target.as_str()),
                sh_quote(&base_in_container),
                sh_quote(out_rel),
                sh_quote(alp_mirror),
                sh_quote(alp_branch),
            );
            if !mini_url.is_empty() {
                build_cmd.push_str(&format!(" --minirootfs-url {}", sh_quote(mini_url)));
            }
            if !mini_sha.is_empty() {
                build_cmd.push_str(&format!(" --minirootfs-sha256 {}", sh_quote(mini_sha)));
            }
            if compress {
                build_cmd.push_str(" --compress");
            }
            build_cmd.push_str(&format!(" && bash builder/check-image.sh {}", sh_quote(out_rel)));
            let args = vec![
                "run".to_string(),
                "--rm".to_string(),
                "--privileged".to_string(),
                "-v".to_string(),
                vol,
                "-w".to_string(),
                "/workspace".to_string(),
                img_tag.to_string(),
                "bash".to_string(),
                "-c".to_string(),
                build_cmd,
            ];
            let st = Command::new("docker").args(&args).status()?;
            if !st.success() {
                bail!("Docker build failed with {st}");
            }
        }
        RunnerKind::Auto => unreachable!(),
    }

    let out_img = ctx.root.join(out_rel);
    if out_img.is_file() {
        let digest = compute_sha256(&out_img)?;
        let sha_path = ctx.root.join(format!("{out_rel}.sha256"));
        std::fs::write(&sha_path, format!("{digest}  alpinebox-rockchip-rk322x.img\n"))?;
        println!("[build] Checksum SHA-256 gravado em '{}'", sha_path.display());
    }
    let out_xz = ctx.root.join(format!("{out_rel}.xz"));
    if compress && out_xz.is_file() {
        let digest = compute_sha256(&out_xz)?;
        let sha_xz_path = ctx.root.join(format!("{out_rel}.xz.sha256"));
        std::fs::write(&sha_xz_path, format!("{digest}  alpinebox-rockchip-rk322x.img.xz\n"))?;
        println!("[build] Imagem comprimida e checksum gravado em '{}'", out_xz.display());
    }
    Ok(())
}

pub fn run_flash(ctx: &AppContext, image_opt: Option<&Path>) -> Result<()> {
    let default_img = ctx.root.join(".btv/out/alpinebox-rockchip-rk322x.img");
    let image = image_opt.unwrap_or(&default_img);
    if !image.is_file() {
        bail!(
            "Imagem para flash nao encontrada em '{}'. Execute 'btv build' ou informe --image.",
            image.display()
        );
    }

    if cfg!(target_os = "linux") {
        let cache_dir = ctx.root.join(".btv/cache");
        let loader = cache_dir.join(&ctx.sources.rkbin.loader_name);
        println!("[flash] Verificando dispositivo Rockchip USB (2207:320b)...");
        let ld = Command::new("sudo").args(["rkdeveloptool", "ld"]).output()?;
        let ld_txt = String::from_utf8_lossy(&ld.stdout);
        println!("{ld_txt}");
        if ld_txt.to_lowercase().contains("maskrom") {
            let effective_loader = if loader.is_file() {
                verify_sha256_if_configured(&loader, &ctx.sources.rkbin.loader_sha256)?;
                Some(loader)
            } else if !ctx.sources.rkbin.loader_url.trim().is_empty() {
                Some(ensure_cached_download(
                    &cache_dir,
                    &ctx.sources.rkbin.loader_name,
                    &ctx.sources.rkbin.loader_url,
                    &ctx.sources.rkbin.loader_sha256,
                )?)
            } else {
                None
            };
            if let Some(ldr) = effective_loader {
                let st = Command::new("sudo")
                    .args(["rkdeveloptool", "db"])
                    .arg(&ldr)
                    .status()?;
                if !st.success() {
                    bail!("rkdeveloptool db failed");
                }
            }
        }
        let st_wl = Command::new("sudo")
            .args(["rkdeveloptool", "wl", "0x0"])
            .arg(image)
            .status()?;
        if !st_wl.success() {
            bail!("rkdeveloptool wl failed");
        }
        let _ = Command::new("sudo").args(["rkdeveloptool", "rd"]).status();
        println!("[flash] Gravacao concluida! Desconecte o cabo USB Macho-Macho antes de ligar na TV.");
        return Ok(());
    }

    if cfg!(windows) {
        let wsl_distro = detect_wsl_linux_distro();
        let ld_out = wsl_bash_command(
            wsl_distro.as_deref(),
            "which rkdeveloptool && sudo rkdeveloptool ld || true",
        )
        .output();
        if let Ok(out) = ld_out {
            let txt = String::from_utf8_lossy(&out.stdout);
            if txt.contains("Maskrom") || txt.contains("Loader") {
                let img_wsl = to_wsl_path(image);
                let cmd = format!("sudo rkdeveloptool wl 0x0 '{img_wsl}' && sudo rkdeveloptool rd");
                let st = wsl_bash_command(wsl_distro.as_deref(), &cmd).status()?;
                if st.success() {
                    println!("[flash] Gravacao via WSL2 concluida!");
                    return Ok(());
                }
            }
        }

        println!("==================================================================");
        println!(" FLASH USB ROCKCHIP NO WINDOWS (VID 2207 / PID 320b)");
        println!("==================================================================");
        println!(" Para gravar pelo Windows usando WSL2 (usbipd-win):");
        println!("  1. Abra PowerShell como Admin e liste dispositivos:");
        println!("       usbipd list");
        println!("  2. Anexe o dispositivo Rockchip (2207:320b) ao WSL:");
        println!("       usbipd bind --busid <BUSID>");
        println!("       usbipd attach --wsl --busid <BUSID>");
        println!("  3. Instale 'rkdeveloptool' no WSL Ubuntu e rode novamente:");
        println!("       btv flash --image \"{}\"", image.display());
        println!(" Alternativa nativa Windows: use RKDevTool / upgrade_tool apontando para:");
        println!("   {}", image.display());
        println!("==================================================================");
        return Ok(());
    }

    bail!("Flash USB direto nao suportado nesta plataforma; grave '{}' manualmente.", image.display());
}
