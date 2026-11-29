use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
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

pub fn run_build(
    ctx: &AppContext,
    target: BuildTarget,
    runner: RunnerKind,
    base_image: Option<&Path>,
) -> Result<()> {
    if let Some(img) = base_image {
        let expected_sha = match target {
            BuildTarget::Fusion | BuildTarget::Armbian => &ctx.sources.images.armbian.sha256,
            BuildTarget::Libreelec => &ctx.sources.images.libreelec.sha256,
        };
        verify_sha256_if_configured(img, expected_sha)?;
    }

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
                .arg("--out")
                .arg(out_rel);
            if let Some(img) = base_image {
                cmd.arg("--base-image").arg(img);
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
            let base_arg = match base_image {
                Some(img) => format!(" --base-image '{}'", to_wsl_path(img)),
                None => String::new(),
            };
            let wsl_cmd = format!(
                "cd '{root_wsl}' && sudo bash builder/build-image.sh --plan '{stage_wsl}/build-plan.json' --stage '{stage_wsl}' --target '{}' --out '{out_rel}'{} && sudo bash builder/check-image.sh '{out_rel}'",
                target.as_str(),
                base_arg
            );
            println!("[build] Executando no WSL2: {wsl_cmd}");
            let status = Command::new("wsl")
                .args(["bash", "-lc", &wsl_cmd])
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
            let mut build_cmd = format!(
                "bash builder/build-image.sh --plan .btv/stage/build-plan.json --stage .btv/stage --target {} --out {out_rel}",
                target.as_str()
            );
            if let Some(img) = base_image {
                let p = img.to_string_lossy().replace('\\', "/");
                build_cmd.push_str(&format!(" --base-image '{p}'"));
            }
            build_cmd.push_str(&format!(" && bash builder/check-image.sh {out_rel}"));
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
        let loader = ctx.root.join(".btv/cache").join(&ctx.sources.rkbin.loader_name);
        println!("[flash] Verificando dispositivo Rockchip USB (2207:320b)...");
        let ld = Command::new("sudo").args(["rkdeveloptool", "ld"]).output()?;
        let ld_txt = String::from_utf8_lossy(&ld.stdout);
        println!("{ld_txt}");
        if ld_txt.to_lowercase().contains("maskrom") && loader.is_file() {
            let st = Command::new("sudo")
                .args(["rkdeveloptool", "db"])
                .arg(&loader)
                .status()?;
            if !st.success() {
                bail!("rkdeveloptool db failed");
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
        let ld_out = Command::new("wsl")
            .args(["bash", "-lc", "which rkdeveloptool && sudo rkdeveloptool ld || true"])
            .output();
        if let Ok(out) = ld_out {
            let txt = String::from_utf8_lossy(&out.stdout);
            if txt.contains("Maskrom") || txt.contains("Loader") {
                let img_wsl = to_wsl_path(image);
                let cmd = format!("sudo rkdeveloptool wl 0x0 '{img_wsl}' && sudo rkdeveloptool rd");
                let st = Command::new("wsl").args(["bash", "-lc", &cmd]).status()?;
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
