mod common;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_daemon;
mod led_daemon;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod splash;
mod web_hub;

use crate::common::{RuntimeConfig, install_signal_handlers};

fn main() {
    install_signal_handlers();

    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("");
    let rest = if args.len() > 2 { &args[2..] } else { &[] };

    let code = match mode {
        "web-hub" => web_hub::run(rest),
        "led-daemon" => {
            let cfg = RuntimeConfig::load();
            led_daemon::run(&cfg)
        }
        "ir-daemon" => {
            let cfg = RuntimeConfig::load();
            ir_daemon::run(&cfg, rest)
        }
        "splash" => {
            let cfg = RuntimeConfig::load();
            splash::run(&cfg, rest)
        }
        "--version" | "-V" => {
            println!(
                "linuxbox-daemon {} ({})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::ARCH
            );
            0
        }
        _ => {
            eprintln!("Usage: linuxbox-daemon <web-hub|led-daemon|ir-daemon|splash|--version> [args]");
            2
        }
    };
    std::process::exit(code);
}
