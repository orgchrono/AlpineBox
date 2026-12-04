use std::collections::{HashMap, HashSet};

use crate::board::{BoardSpec, PinDriveState};
use crate::config::{ImageSource, SourcesManifest, UserConfig};
use crate::edition::EditionSpec;
use crate::profile::ProfileSpec;
use crate::remote::{parse_hex_or_dec_u32, RemoteSpec, KNOWN_LINUX_KEY_NAMES};
use crate::SchemaError;

fn validate_semantic_target<'a>(role_name: &str, raw_target: &'a str) -> Result<&'a str, SchemaError> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid led_semantics.{role_name} target '{raw_target}'"
        )));
    }
    let target_state = trimmed.strip_prefix("blink:").unwrap_or(trimmed);
    if target_state.is_empty()
        || !target_state
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid state reference '{target_state}' in led_semantics.{role_name}"
        )));
    }
    Ok(target_state)
}

fn is_valid_cpu_list(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    raw.split(',').all(|seg| {
        if let Some((start, end)) = seg.split_once('-') {
            !start.is_empty()
                && !end.is_empty()
                && start.chars().all(|c| c.is_ascii_digit())
                && end.chars().all(|c| c.is_ascii_digit())
        } else {
            !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit())
        }
    })
}

fn validate_irq_rule_target(target: &str) -> bool {
    matches!(
        target,
        "net" | "storage" | "display" | "gpu_vpu" | "usb_dma" | "skip" | "last" | "big" | "little"
    ) || is_valid_cpu_list(target)
}

fn is_valid_kernel_module_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn validate_gpio_pin(
    soc: &str,
    owner: &str,
    chip: &str,
    line: u32,
    protected: &HashSet<(&str, u32)>,
) -> Result<(), SchemaError> {
    let is_rk322x = soc.trim().to_ascii_uppercase().starts_with("RK322");
    let valid_chip = if is_rk322x {
        matches!(chip, "gpiochip0" | "gpiochip1" | "gpiochip2" | "gpiochip3")
    } else {
        matches!(
            chip,
            "gpiochip0"
                | "gpiochip1"
                | "gpiochip2"
                | "gpiochip3"
                | "gpiochip4"
                | "gpiochip5"
                | "gpiochip6"
                | "gpiochip7"
        )
    };
    if !valid_chip {
        let range_hint = if is_rk322x {
            "gpiochip0..3"
        } else {
            "gpiochip0..7"
        };
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid chip '{chip}' (expected {range_hint})"
        )));
    }
    let max_lines = if is_rk322x { 32 } else { 256 };
    if line >= max_lines {
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid line {line} (expected 0..{})",
            max_lines - 1
        )));
    }
    if protected.contains(&(chip, line)) {
        return Err(SchemaError::Validation(format!(
            "{owner} pin {chip}:{line} collides with protected_gpios"
        )));
    }
    Ok(())
}

pub fn validate_all(
    config: &UserConfig,
    board: &BoardSpec,
    profiles: &[ProfileSpec],
) -> Result<(), SchemaError> {
    if config.device.hostname.trim().is_empty()
        || !config
            .device
            .hostname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid device.hostname '{}': use ASCII letters, digits, or '-'",
            config.device.hostname
        )));
    }

    if config.device.user.trim().is_empty()
        || !config
            .device
            .user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid device.user '{}'",
            config.device.user
        )));
    }

    let min_pct = crate::defaults::DEFAULTS.leds.intensity_min_pct;
    let max_pct = crate::defaults::DEFAULTS.leds.intensity_max_pct;
    if !(min_pct..=max_pct).contains(&config.leds.intensity_pct) {
        return Err(SchemaError::Validation(format!(
            "leds.intensity_pct {} must be between {} and {}",
            config.leds.intensity_pct, min_pct, max_pct
        )));
    }

    if let Some(standby_pct) = config.leds.standby_intensity_pct
        && !(min_pct..=max_pct).contains(&standby_pct)
    {
        return Err(SchemaError::Validation(format!(
            "leds.standby_intensity_pct {} must be between {} and {}",
            standby_pct, min_pct, max_pct
        )));
    }

    if !(500..=10000).contains(&config.power.triple_tap_window_ms) {
        return Err(SchemaError::Validation(format!(
            "power.triple_tap_window_ms {} must be between 500 and 10000",
            config.power.triple_tap_window_ms
        )));
    }

    if board.ram_mb == 0 {
        return Err(SchemaError::Validation("board.ram_mb must be > 0".into()));
    }

    let max_cma = (board.ram_mb / 4).max(16);
    if board.boot.cma_mb < 16 || board.boot.cma_mb > max_cma {
        return Err(SchemaError::Validation(format!(
            "board.boot.cma_mb {} must be between 16 and {} (25% of {}MB RAM)",
            board.boot.cma_mb, max_cma, board.ram_mb
        )));
    }

    let zram_mb = config
        .memory
        .zram_mb
        .unwrap_or(board.memory.default_zram_mb);
    let max_zram = (board.ram_mb * 75) / 100;
    if zram_mb > max_zram {
        return Err(SchemaError::Validation(format!(
            "zram_mb ({zram_mb} MB) exceeds 75% of board RAM ({max_zram} MB of {} MB)",
            board.ram_mb
        )));
    }

    let swappiness = config.memory.swappiness.unwrap_or(board.memory.swappiness);
    if swappiness > 100 {
        return Err(SchemaError::Validation(format!(
            "swappiness ({swappiness}) must be <= 100"
        )));
    }

    for (idx, rule) in board.performance.irq_rules.iter().enumerate() {
        let pat = rule.pattern.trim();
        if pat.is_empty() || rule.pattern.chars().any(|c| matches!(c, '\n' | '\r' | '\t')) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.performance.irq_rules[{idx}].pattern '{}': must be non-empty single line without tabs",
                rule.pattern
            )));
        }
        let tgt = rule.target.trim();
        if !validate_irq_rule_target(tgt) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.performance.irq_rules[{idx}].target '{}': expected logical class (net/storage/display/gpu_vpu/usb_dma/skip/last/big/little) or CPU list (e.g. 1 or 2-3)",
                rule.target
            )));
        }
    }

    for (idx, m) in board.boot.kernel_modules.iter().enumerate() {
        if !is_valid_kernel_module_name(m) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.boot.kernel_modules[{idx}] '{}': use 1..64 ASCII letters, digits, '_' or '-'",
                m
            )));
        }
    }
    for (idx, m) in board.ir.driver_modules.iter().enumerate() {
        if !is_valid_kernel_module_name(m) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.ir.driver_modules[{idx}] '{}': use 1..64 ASCII letters, digits, '_' or '-'",
                m
            )));
        }
    }

    let protected: HashSet<(&str, u32)> = board
        .protected_gpios
        .iter()
        .map(|g| (g.chip.as_str(), g.line))
        .collect();

    let mut seen_led_pins: HashMap<(&str, u32), String> = HashMap::new();
    let mut seen_roles = HashSet::new();

    for led in &board.leds {
        validate_gpio_pin(
            &board.soc,
            &format!("LED '{}'", led.role.as_str()),
            &led.chip,
            led.line,
            &protected,
        )?;
        if let Some(prev_role) =
            seen_led_pins.insert((led.chip.as_str(), led.line), led.role.as_str().to_string())
        {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED GPIO {}:{} used by both '{}' and '{}'",
                led.chip,
                led.line,
                prev_role,
                led.role.as_str()
            )));
        }
        if !seen_roles.insert(led.role) {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED role '{}' in board '{}'",
                led.role.as_str(),
                board.id
            )));
        }
        if let Some(ch) = led.channel.as_deref()
            && (ch.is_empty()
                || !ch
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        {
            return Err(SchemaError::Validation(format!(
                "Invalid channel '{}' on LED '{}'",
                ch,
                led.role.as_str()
            )));
        }
        if let Some(off) = led.off_state {
            let conflicts = (!led.active_low && off == PinDriveState::High)
                || (led.active_low && off == PinDriveState::Low);
            if conflicts {
                return Err(SchemaError::Validation(format!(
                    "LED '{}' off_state '{}' conflicts with active_low = {}",
                    led.role.as_str(),
                    off.as_str(),
                    led.active_low
                )));
            }
        }
        for (duty_kind, duty_opt) in [
            ("default_duty", led.default_duty),
            ("standby_duty", led.standby_duty),
        ] {
            if let Some(duty) = duty_opt
                && !(1..=99).contains(&duty)
            {
                return Err(SchemaError::Validation(format!(
                    "Invalid {} ({duty}%) on LED '{}' (expected 1..=99)",
                    duty_kind,
                    led.role.as_str()
                )));
            }
        }
    }

    let mut seen_state_names = HashSet::new();
    for preset in &board.led_states {
        if preset.name.is_empty()
            || !preset
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(SchemaError::Validation(format!(
                "Invalid led_states preset name '{}' (use ASCII letters, digits, '_' or '-')",
                preset.name
            )));
        }
        if !seen_state_names.insert(preset.name.as_str()) {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED state name '{}' in board '{}'",
                preset.name, board.id
            )));
        }
        if preset.pins.is_empty() {
            return Err(SchemaError::Validation(format!(
                "LED state '{}' must declare at least one pin",
                preset.name
            )));
        }
        if !preset.color.is_empty()
            && !preset
                .color
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(SchemaError::Validation(format!(
                "Invalid LED state color '{}' in '{}' (use ASCII letters, digits, '_' or '-')",
                preset.color, preset.name
            )));
        }
        let mut preset_pins = HashSet::new();
        for pin in &preset.pins {
            validate_gpio_pin(
                &board.soc,
                &format!("LED state '{}'", preset.name),
                &pin.chip,
                pin.line,
                &protected,
            )?;
            if let Some(duty) = pin.duty
                && (duty == 0 || duty >= 100 || pin.state != PinDriveState::High)
            {
                return Err(SchemaError::Validation(format!(
                    "Invalid duty cycle ({duty}%) on {}:{} inside LED state '{}' (requires state = \"high\" and 1..=99)",
                    pin.chip, pin.line, preset.name
                )));
            }
            if !preset_pins.insert((pin.chip.as_str(), pin.line)) {
                return Err(SchemaError::Validation(format!(
                    "Duplicate pin {}:{} inside LED state '{}'",
                    pin.chip, pin.line, preset.name
                )));
            }
        }
    }

    for (role_name, raw_target) in board.led_semantics.entries() {
        validate_semantic_target(role_name, raw_target)?;
    }

    let effective_semantics = config.leds.resolve_semantics(&board.led_semantics);
    for (role_name, raw_target) in effective_semantics.entries() {
        validate_semantic_target(role_name, raw_target)?;
    }

    if !board.led_states.is_empty() {
        for &(role_name, raw_target) in config.leds.preset.role_overrides() {
            let target_state = validate_semantic_target(role_name, raw_target)?;
            if !seen_state_names.contains(target_state) {
                return Err(SchemaError::Validation(format!(
                    "Preset '{}' maps leds.semantics.{} to unknown state '{}' in board '{}'",
                    config.leds.preset.as_str(),
                    role_name,
                    target_state,
                    board.id
                )));
            }
        }
        for (role_name, opt_target) in config.leds.semantics.entries() {
            if let Some(raw_target) = opt_target {
                let target_state = validate_semantic_target(role_name, raw_target)?;
                if !seen_state_names.contains(target_state) {
                    return Err(SchemaError::Validation(format!(
                        "leds.semantics.{} references unknown state '{}' in board '{}'",
                        role_name, target_state, board.id
                    )));
                }
            }
        }
    }

    let mut svc_runlevel: HashMap<&str, &str> = HashMap::new();
    for prof in profiles {
        for (lvl, list) in [
            ("sysinit", &prof.openrc.sysinit),
            ("boot", &prof.openrc.boot),
            ("default", &prof.openrc.default),
        ] {
            for svc in list {
                if let Some(prev_lvl) = svc_runlevel.insert(svc.as_str(), lvl)
                    && prev_lvl != lvl
                {
                    return Err(SchemaError::Validation(format!(
                        "OpenRC conflict: service '{}' assigned to both '{}' and '{}' (profile '{}')",
                        svc, prev_lvl, lvl, prof.id
                    )));
                }
            }
        }
    }

    Ok(())
}

pub fn validate_edition(edition: &EditionSpec) -> Result<(), SchemaError> {
    if edition.id.trim().is_empty()
        || !edition
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid edition id '{}'",
            edition.id
        )));
    }
    if edition.rootfs_layers.is_empty() {
        return Err(SchemaError::Validation(format!(
            "Edition '{}' must declare at least one rootfs layer",
            edition.id
        )));
    }
    for layer in &edition.rootfs_layers {
        if !matches!(
            layer.as_str(),
            "minirootfs" | "core-rootfs" | "tv-rootfs" | "pc-rootfs" | "libreelec" | "armbian"
        ) {
            return Err(SchemaError::Validation(format!(
                "Edition '{}' references unknown rootfs layer '{}'",
                edition.id, layer
            )));
        }
    }
    if !matches!(
        edition.builder_target.as_str(),
        "fusion" | "tv" | "pcbox" | "core" | "libreelec" | "armbian"
    ) {
        return Err(SchemaError::Validation(format!(
            "Edition '{}' has invalid builder_target '{}'",
            edition.id, edition.builder_target
        )));
    }
    Ok(())
}

fn is_valid_action_target(act: &str) -> bool {
    let trimmed = act.trim();
    trimmed == "noop"
        || trimmed.starts_with("power:")
        || trimmed.starts_with("mode:")
        || trimmed.starts_with("kodi:")
        || trimmed.starts_with("pcbox:")
        || trimmed.starts_with("led:")
}

pub fn validate_remote(remote: &RemoteSpec) -> Result<(), SchemaError> {
    if remote.id.trim().is_empty()
        || !remote
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid remote id '{}'",
            remote.id
        )));
    }
    if !matches!(
        remote.protocol.as_str(),
        "nec" | "rc-5" | "rc-6" | "sony" | "jvc" | "rc5" | "rc6"
    ) {
        return Err(SchemaError::Validation(format!(
            "Remote '{}' uses unsupported IR protocol '{}'",
            remote.id, remote.protocol
        )));
    }
    for (sc_str, key_name) in &remote.scancodes {
        if parse_hex_or_dec_u32(sc_str).is_none() {
            return Err(SchemaError::Validation(format!(
                "Remote '{}' has invalid scancode '{}'",
                remote.id, sc_str
            )));
        }
        let known = KNOWN_LINUX_KEY_NAMES.contains(&key_name.as_str())
            || ((key_name.starts_with("KEY_") || key_name.starts_with("BTN_"))
                && key_name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'));
        if !known {
            return Err(SchemaError::Validation(format!(
                "Remote '{}' maps {} to unknown Linux keycode '{}'",
                remote.id, sc_str, key_name
            )));
        }
    }
    for (mode_name, map) in [
        ("linuxtv", &remote.actions.linuxtv),
        ("pcbox", &remote.actions.pcbox),
    ] {
        for (key, action) in map {
            if !key.starts_with("KEY_") && !key.starts_with("BTN_") {
                return Err(SchemaError::Validation(format!(
                    "Remote '{}' actions.{mode_name} key '{key}' must start with KEY_ or BTN_",
                    remote.id
                )));
            }
            if !is_valid_action_target(action) {
                return Err(SchemaError::Validation(format!(
                    "Remote '{}' actions.{mode_name}.{key} has invalid action '{action}'",
                    remote.id
                )));
            }
        }
    }
    Ok(())
}

fn validate_optional_http_url(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(SchemaError::Validation(format!(
            "Invalid URL in sources.{field} '{raw}': must start with http:// or https://"
        )));
    }
    Ok(())
}

fn validate_required_http_url(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SchemaError::Validation(format!(
            "Missing required URL in sources.{field}"
        )));
    }
    validate_optional_http_url(field, trimmed)
}

fn validate_optional_sha256(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() != 64 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(SchemaError::Validation(format!(
            "Invalid SHA-256 in sources.{field} '{raw}': expected 64 hex chars"
        )));
    }
    Ok(())
}

fn validate_image_source(name: &str, img: &ImageSource) -> Result<(), SchemaError> {
    for (sub, url) in [
        ("url", img.url.as_str()),
        ("page_url", img.page_url.as_str()),
        ("releases_url", img.releases_url.as_str()),
        ("releases_api_url", img.releases_api_url.as_str()),
        ("repo_url", img.repo_url.as_str()),
    ] {
        validate_optional_http_url(&format!("{name}.{sub}"), url)?;
    }
    validate_optional_sha256(&format!("{name}.sha256"), &img.sha256)?;
    Ok(())
}

pub fn validate_sources(sources: &SourcesManifest) -> Result<(), SchemaError> {
    for (field, url) in [
        ("rkbin.loader_url", sources.rkbin.loader_url.as_str()),
        ("rkbin.repo_url", sources.rkbin.repo_url.as_str()),
        ("rkbin.alt_loader_url", sources.rkbin.alt_loader_url.as_str()),
        ("rkbin.rkdeveloptool_url", sources.rkbin.rkdeveloptool_url.as_str()),
        ("nura.home_url", sources.nura.home_url.as_str()),
        ("nura.wiki_url", sources.nura.wiki_url.as_str()),
        ("nura.pmbootstrap_repo", sources.nura.pmbootstrap_repo.as_str()),
        ("nura.pmaports_repo", sources.nura.pmaports_repo.as_str()),
        ("nura.repo_mirror", sources.nura.repo_mirror.as_str()),
        ("nura.images_url", sources.nura.images_url.as_str()),
        ("rootfs.mirror", sources.rootfs.mirror.as_str()),
        ("rootfs.pmbootstrap_repo", sources.rootfs.pmbootstrap_repo.as_str()),
        ("rootfs.minirootfs_url", sources.rootfs.minirootfs_url.as_str()),
        ("kodi.widevine_modules_url", sources.kodi.widevine_modules_url.as_str()),
        ("kodi.widevine_base_url", sources.kodi.widevine_base_url.as_str()),
    ] {
        validate_optional_http_url(field, url)?;
    }

    for (field, sha) in [
        ("rkbin.loader_sha256", sources.rkbin.loader_sha256.as_str()),
        ("rootfs.minirootfs_sha256", sources.rootfs.minirootfs_sha256.as_str()),
    ] {
        validate_optional_sha256(field, sha)?;
    }

    validate_image_source("images.armbian", &sources.images.armbian)?;
    validate_image_source("images.libreelec", &sources.images.libreelec)?;
    if let Some(multitool) = &sources.images.multitool {
        validate_image_source("images.multitool", multitool)?;
    }

    let mut seen_repos = HashSet::new();
    for repo in &sources.kodi.repos {
        let id = repo.id.trim();
        if id.is_empty() {
            return Err(SchemaError::Validation(
                "sources.kodi.repos entry has empty id".into(),
            ));
        }
        if !seen_repos.insert(id) {
            return Err(SchemaError::Validation(format!(
                "Duplicate Kodi repo id '{id}' in sources.kodi.repos"
            )));
        }
        validate_required_http_url(&format!("kodi.repos[{id}].xml_url"), &repo.xml_url)?;
        validate_required_http_url(&format!("kodi.repos[{id}].datadir"), &repo.datadir)?;
        validate_optional_http_url(
            &format!("kodi.repos[{id}].zip_fallback_url"),
            &repo.zip_fallback_url,
        )?;
        validate_optional_http_url(&format!("kodi.repos[{id}].project_url"), &repo.project_url)?;
    }

    Ok(())
}
