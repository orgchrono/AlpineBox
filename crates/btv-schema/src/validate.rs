use std::collections::{HashMap, HashSet};

use crate::board::{BoardSpec, PinDriveState};
use crate::config::UserConfig;
use crate::profile::ProfileSpec;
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

fn validate_gpio_pin(
    owner: &str,
    chip: &str,
    line: u32,
    protected: &HashSet<(&str, u32)>,
) -> Result<(), SchemaError> {
    if !matches!(chip, "gpiochip0" | "gpiochip1" | "gpiochip2" | "gpiochip3") {
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid chip '{chip}' (expected gpiochip0..3)"
        )));
    }
    if line >= 32 {
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid line {line} (expected 0..31)"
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

    if !(5..=100).contains(&config.leds.intensity_pct) {
        return Err(SchemaError::Validation(format!(
            "leds.intensity_pct {} must be between 5 and 100",
            config.leds.intensity_pct
        )));
    }

    if let Some(standby_pct) = config.leds.standby_intensity_pct
        && !(5..=100).contains(&standby_pct)
    {
        return Err(SchemaError::Validation(format!(
            "leds.standby_intensity_pct {} must be between 5 and 100",
            standby_pct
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

    let protected: HashSet<(&str, u32)> = board
        .protected_gpios
        .iter()
        .map(|g| (g.chip.as_str(), g.line))
        .collect();

    let mut seen_led_pins: HashMap<(&str, u32), String> = HashMap::new();
    let mut seen_roles = HashSet::new();

    for led in &board.leds {
        validate_gpio_pin(
            &format!("LED '{}'", led.role.as_str()),
            &led.chip,
            led.line,
            &protected,
        )?;
        if let Some(prev_role) = seen_led_pins.insert((led.chip.as_str(), led.line), led.role.as_str().to_string()) {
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
        for (duty_kind, duty_opt) in [("default_duty", led.default_duty), ("standby_duty", led.standby_duty)] {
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
