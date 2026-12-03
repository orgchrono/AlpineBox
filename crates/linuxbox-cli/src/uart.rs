use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::Local;

use crate::context::AppContext;

pub fn list_serial_ports() -> Result<Vec<String>> {
    let ports = serialport::available_ports().context("Failed to enumerate serial ports")?;
    Ok(ports.into_iter().map(|p| p.port_name).collect())
}

pub fn run_uart_monitor(ctx: &AppContext, port_opt: Option<&str>, baud: u32) -> Result<()> {
    let ports = list_serial_ports()?;
    let port_name = match port_opt {
        Some(p) if !p.trim().is_empty() => p.trim().to_string(),
        _ => {
            if ports.is_empty() {
                bail!("Nenhuma porta serial detectada (conecte o adaptador USB-TTL UART e informe --port).");
            }
            println!("[uart] Portas disponiveis: {}", ports.join(", "));
            ports[0].clone()
        }
    };

    fs::create_dir_all(ctx.logs_dir())?;
    let ts = Local::now().format("%Y%m%d_%H%M%S");
    let log_path = ctx.logs_dir().join(format!("uart_{ts}.log"));
    let mut log_file = OpenOptions::new().create(true).append(true).open(&log_path)?;

    println!("[uart] Abrindo {port_name} @ {baud} 8N1 (Ctrl+C para sair)...");
    println!("[uart] Gravando log em '{}'", log_path.display());

    let mut port = serialport::new(&port_name, baud)
        .timeout(Duration::from_millis(250))
        .open()
        .with_context(|| format!("Failed to open serial port '{port_name}'"))?;

    let mut buf = [0u8; 1024];
    let mut stdout = io::stdout();
    loop {
        match port.read(&mut buf) {
            Ok(n) if n > 0 => {
                let slice = &buf[..n];
                let _ = stdout.write_all(slice);
                let _ = stdout.flush();
                let _ = log_file.write_all(slice);
            }
            Ok(_) => {}
            Err(ref e) if e.kind() == io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.into()),
        }
    }
}
