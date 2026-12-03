use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout};
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use btv_schema::{DeviceConfig, LedGroup, LedPinDrive, LedRole, LedStatePreset, PinDriveState};
use image::RgbImage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::context::AppContext;
use crate::ssh::spawn_ssh_stdio;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CameraCalibOptions {
    pub host: String,
    pub window: String,
    pub explicit_pins: Option<Vec<(String, u32)>>,
    pub all_free: bool,
    pub camera_url: String,
    pub settle_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LedRoi {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub peak_delta: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoiSample {
    pub energy: f32,
    pub peak_delta: f32,
    pub hue_deg: f32,
    pub sat: f32,
    pub dr_mean: f32,
    pub dg_mean: f32,
    pub db_mean: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CameraSampleDiagnostic {
    pub group: String,
    pub pins: String,
    pub hue_deg: f32,
    pub sat: f32,
    pub energy: f32,
    pub peak_delta: f32,
    pub classified: String,
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Debug, Clone)]
struct ParsedHttpUrl {
    host: String,
    port: u16,
    path: String,
    auth: Option<String>,
}

fn parse_http_url(url: &str) -> Result<ParsedHttpUrl> {
    let rest = url
        .trim()
        .strip_prefix("http://")
        .with_context(|| {
            format!(
                "Camera URL '{}' must start with http:// (e.g. http://192.168.100.50:8080/shot.jpg or /video)",
                url
            )
        })?;
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (auth, host_port) = match authority.rsplit_once('@') {
        Some((creds, hp)) => (Some(creds.to_string()), hp),
        None => (None, authority),
    };
    let (host, port) = if let Some(hp) = host_port.strip_prefix('[') {
        let end = hp.find(']').context("Invalid IPv6 host in camera URL")?;
        let h = &hp[..end];
        let after = &hp[end + 1..];
        let p = if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().context("Invalid port in camera URL")?
        } else {
            80
        };
        (format!("[{h}]"), p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str.parse::<u16>().context("Invalid port in camera URL")?;
        (h.to_string(), p)
    } else {
        (host_port.to_string(), 80)
    };
    if host.is_empty() {
        bail!("Missing host in camera URL '{url}'");
    }
    Ok(ParsedHttpUrl {
        host,
        port,
        path: if path_part.is_empty() {
            "/".to_string()
        } else {
            path_part.to_string()
        },
        auth,
    })
}

fn resolve_redirect(base: &ParsedHttpUrl, location: &str) -> String {
    let loc = location.trim();
    if loc.starts_with("http://") {
        return loc.to_string();
    }
    let path = if loc.starts_with('/') {
        loc.to_string()
    } else {
        format!("/{loc}")
    };
    let creds = base
        .auth
        .as_ref()
        .map(|a| format!("{a}@"))
        .unwrap_or_default();
    format!("http://{creds}{}:{}{path}", base.host, base.port)
}

fn read_http_headers(stream: &mut TcpStream) -> Result<(u16, HashMap<String, String>, Vec<u8>)> {
    let mut raw = Vec::new();
    let mut tmp = [0u8; 4096];
    let hdr_end;
    let sep_len;
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            bail!("Unexpected EOF while reading HTTP headers from camera");
        }
        raw.extend_from_slice(&tmp[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            hdr_end = pos;
            sep_len = 4;
            break;
        }
        if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
            hdr_end = pos;
            sep_len = 2;
            break;
        }
        if raw.len() > MAX_HEADER_BYTES {
            bail!("HTTP response headers exceeded {} bytes", MAX_HEADER_BYTES);
        }
    }

    let hdr_text = String::from_utf8_lossy(&raw[..hdr_end]);
    let mut lines = hdr_text.lines();
    let status_line = lines.next().context("Empty HTTP response from camera")?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .with_context(|| format!("Invalid HTTP status line: '{status_line}'"))?;

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let leftover = raw[hdr_end + sep_len..].to_vec();
    Ok((status_code, headers, leftover))
}

fn read_chunked_body(stream: &mut TcpStream, leftover: Vec<u8>) -> Result<Vec<u8>> {
    let mut raw = leftover;
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut buf = [0u8; 8192];

    loop {
        let line_end = loop {
            if let Some(rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") {
                break pos + rel;
            }
            let n = stream.read(&mut buf)?;
            if n == 0 {
                bail!("Unexpected EOF in chunked HTTP camera stream");
            }
            if raw.len() + n > MAX_FRAME_BYTES * 2 {
                bail!("Chunked HTTP stream exceeded safety cap");
            }
            raw.extend_from_slice(&buf[..n]);
        };

        let size_line = String::from_utf8_lossy(&raw[pos..line_end]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .with_context(|| format!("Invalid HTTP chunk size '{size_hex}'"))?;
        pos = line_end + 2;
        if chunk_len == 0 {
            break;
        }
        if out.len() + chunk_len > MAX_FRAME_BYTES {
            bail!("Camera frame exceeded {} bytes limit", MAX_FRAME_BYTES);
        }
        while raw.len() < pos + chunk_len + 2 {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                bail!("Unexpected EOF inside HTTP chunk payload");
            }
            raw.extend_from_slice(&buf[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len + 2;
    }
    Ok(out)
}

fn extract_first_jpeg_from_stream(stream: &mut TcpStream, leftover: Vec<u8>) -> Result<Vec<u8>> {
    let mut acc = leftover;
    let mut tmp = [0u8; 8192];
    loop {
        if let Some(soi) = acc.windows(2).position(|w| w == [0xFF, 0xD8])
            && let Some(eoi_rel) = acc[soi + 2..].windows(2).position(|w| w == [0xFF, 0xD9])
        {
            return Ok(acc[soi..soi + 2 + eoi_rel + 2].to_vec());
        }
        if acc.len() > MAX_FRAME_BYTES {
            if let Some(soi) = acc.windows(2).position(|w| w == [0xFF, 0xD8]) {
                acc.drain(..soi);
            } else {
                bail!("No JPEG frame found inside MJPEG stream within 4MB");
            }
        }
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            bail!("MJPEG stream ended before delivering a complete JPEG frame");
        }
        acc.extend_from_slice(&tmp[..n]);
    }
}

fn read_exact_or_eof(
    stream: &mut TcpStream,
    leftover: Vec<u8>,
    content_length: Option<usize>,
) -> Result<Vec<u8>> {
    let mut out = leftover;
    let mut tmp = [0u8; 8192];
    if let Some(len) = content_length {
        if len > MAX_FRAME_BYTES {
            bail!("Camera image Content-Length ({len}) exceeds 4MB limit");
        }
        while out.len() < len {
            let n = stream.read(&mut tmp)?;
            if n == 0 {
                bail!("Truncated camera image ({}/{} bytes)", out.len(), len);
            }
            out.extend_from_slice(&tmp[..n]);
        }
        out.truncate(len);
        return Ok(out);
    }

    while out.len() < MAX_FRAME_BYTES {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&tmp[..n]);
    }
    if out.len() > MAX_FRAME_BYTES {
        bail!("Camera snapshot exceeded 4MB limit");
    }
    Ok(out)
}

fn fetch_http_bytes(url: &str, timeout: Duration, hops_left: u8) -> Result<Vec<u8>> {
    let parsed = parse_http_url(url)?;
    let dial_host = parsed.host.trim_start_matches('[').trim_end_matches(']');
    let addr = format!("{dial_host}:{}", parsed.port)
        .to_socket_addrs()
        .with_context(|| format!("Failed to resolve camera host '{}'", parsed.host))?
        .next()
        .with_context(|| format!("No IP address resolved for '{}'", parsed.host))?;

    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .with_context(|| format!("Failed to connect to camera at {url}"))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let host_hdr = if parsed.port == 80 {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };
    let mut req = format!(
        "GET {} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: btv-led-vision/0.9\r\nAccept: image/jpeg,image/png,multipart/x-mixed-replace,*/*\r\nConnection: close\r\n",
        parsed.path
    );
    if let Some(ref creds) = parsed.auth {
        let _ = write!(req, "Authorization: Basic {}\r\n", encode_base64(creds.as_bytes()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes())?;
    stream.flush()?;

    let (status, headers, leftover) = read_http_headers(&mut stream)?;
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        if hops_left == 0 {
            bail!("Too many HTTP redirects from camera '{url}'");
        }
        let loc = headers
            .get("location")
            .context("HTTP redirect missing Location header")?;
        let next_url = resolve_redirect(&parsed, loc);
        return fetch_http_bytes(&next_url, timeout, hops_left - 1);
    }
    if status >= 400 {
        bail!("Camera HTTP endpoint returned status {status} for '{url}'");
    }

    let ctype = headers
        .get("content-type")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let te = headers
        .get("transfer-encoding")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let clen = headers
        .get("content-length")
        .and_then(|s| s.trim().parse::<usize>().ok());

    if ctype.contains("multipart/x-mixed-replace") {
        extract_first_jpeg_from_stream(&mut stream, leftover)
    } else if te.contains("chunked") {
        read_chunked_body(&mut stream, leftover)
    } else {
        read_exact_or_eof(&mut stream, leftover, clen)
    }
}

pub fn fetch_camera_frame(source: &str, timeout: Duration) -> Result<RgbImage> {
    let trimmed = source.trim();
    let bytes = if let Some(rest) = trimmed.strip_prefix("file://") {
        let local = if rest.starts_with('/') && rest.as_bytes().get(2) == Some(&b':') {
            &rest[1..]
        } else {
            rest
        };
        std::fs::read(local).with_context(|| format!("Failed to read camera file '{local}'"))?
    } else if Path::new(trimmed).is_file() {
        std::fs::read(trimmed).with_context(|| format!("Failed to read camera file '{trimmed}'"))?
    } else {
        fetch_http_bytes(trimmed, timeout, 1)?
    };

    let dyn_img = image::load_from_memory(&bytes)
        .with_context(|| format!("Failed to decode camera snapshot ({} bytes) as JPEG/PNG", bytes.len()))?;
    Ok(dyn_img.to_rgb8())
}

pub fn downscale_rgb(img: &RgbImage, max_width: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || w <= max_width {
        return img.clone();
    }
    let new_w = max_width.max(1);
    let new_h = ((h as u64 * new_w as u64) / w as u64).max(1) as u32;
    let mut out = RgbImage::new(new_w, new_h);
    for y in 0..new_h {
        let sy = ((y as u64 * h as u64) / new_h as u64).min((h - 1) as u64) as u32;
        for x in 0..new_w {
            let sx = ((x as u64 * w as u64) / new_w as u64).min((w - 1) as u64) as u32;
            out.put_pixel(x, y, *img.get_pixel(sx, sy));
        }
    }
    out
}

pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let rf = r.clamp(0.0, 255.0) / 255.0;
    let gf = g.clamp(0.0, 255.0) / 255.0;
    let bf = b.clamp(0.0, 255.0) / 255.0;
    let max_c = rf.max(gf).max(bf);
    let min_c = rf.min(gf).min(bf);
    let delta = max_c - min_c;

    let hue = if delta <= 1e-6 {
        0.0
    } else if (max_c - rf).abs() <= 1e-6 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max_c - gf).abs() <= 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let sat = if max_c <= 1e-6 { 0.0 } else { delta / max_c };
    (hue.rem_euclid(360.0), sat, max_c)
}

pub fn compute_dark_reference(frames: &[&RgbImage]) -> Result<RgbImage> {
    let first = frames.first().context("compute_dark_reference requires >= 1 frame")?;
    let (w, h) = first.dimensions();
    let mut out = (*first).clone();
    for frame in &frames[1..] {
        if frame.dimensions() != (w, h) {
            bail!("Frame dimension mismatch during dark reference calculation");
        }
        for (dst, src) in out.pixels_mut().zip(frame.pixels()) {
            dst[0] = dst[0].min(src[0]);
            dst[1] = dst[1].min(src[1]);
            dst[2] = dst[2].min(src[2]);
        }
    }
    Ok(out)
}

pub fn compute_delta_map(frames: &[&RgbImage]) -> Result<(Vec<f32>, u32, u32)> {
    let first = frames.first().context("compute_delta_map requires >= 1 frame")?;
    let (w, h) = first.dimensions();
    let n_pix = (w as usize) * (h as usize);
    let mut min_r = vec![255u8; n_pix];
    let mut min_g = vec![255u8; n_pix];
    let mut min_b = vec![255u8; n_pix];
    let mut max_r = vec![0u8; n_pix];
    let mut max_g = vec![0u8; n_pix];
    let mut max_b = vec![0u8; n_pix];

    for frame in frames {
        if frame.dimensions() != (w, h) {
            bail!("Frame dimension mismatch during delta map calculation");
        }
        for (i, p) in frame.pixels().enumerate() {
            min_r[i] = min_r[i].min(p[0]);
            min_g[i] = min_g[i].min(p[1]);
            min_b[i] = min_b[i].min(p[2]);
            max_r[i] = max_r[i].max(p[0]);
            max_g[i] = max_g[i].max(p[1]);
            max_b[i] = max_b[i].max(p[2]);
        }
    }

    let mut delta = Vec::with_capacity(n_pix);
    for i in 0..n_pix {
        let dr = (max_r[i] - min_r[i]) as f32;
        let dg = (max_g[i] - min_g[i]) as f32;
        let db = (max_b[i] - min_b[i]) as f32;
        delta.push((dr * dr + dg * dg + db * db).sqrt());
    }
    Ok((delta, w, h))
}

pub fn detect_hotspot_roi(delta_map: &[f32], w: u32, h: u32, min_peak: f32) -> Option<LedRoi> {
    if w == 0 || h == 0 || delta_map.len() != (w as usize) * (h as usize) {
        return None;
    }
    let (mut best_idx, mut peak_delta) = (0usize, 0.0f32);
    for (idx, &val) in delta_map.iter().enumerate() {
        if val > peak_delta {
            peak_delta = val;
            best_idx = idx;
        }
    }
    if peak_delta < min_peak {
        return None;
    }

    let mx = (best_idx % w as usize) as f32;
    let my = (best_idx / w as usize) as f32;
    let r_win = (w.min(h) as f32 * 0.14).max(12.0);
    let r_win_sq = r_win * r_win;
    let thresh = peak_delta * 0.35;

    let x0 = (mx - r_win).floor().max(0.0) as u32;
    let y0 = (my - r_win).floor().max(0.0) as u32;
    let x1 = (mx + r_win).ceil().min((w - 1) as f32) as u32;
    let y1 = (my + r_win).ceil().min((h - 1) as f32) as u32;

    let mut w_sum = 0.0f32;
    let mut cx_sum = 0.0f32;
    let mut cy_sum = 0.0f32;
    let mut area = 0.0f32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 - mx;
            let dy = y as f32 - my;
            if dx * dx + dy * dy > r_win_sq {
                continue;
            }
            let d = delta_map[y as usize * w as usize + x as usize];
            if d >= thresh {
                w_sum += d;
                cx_sum += x as f32 * d;
                cy_sum += y as f32 * d;
                area += 1.0;
            }
        }
    }

    let (cx, cy) = if w_sum > 0.0 {
        (cx_sum / w_sum, cy_sum / w_sum)
    } else {
        (mx, my)
    };
    let max_rad = (w.min(h) as f32 * 0.12).max(6.0);
    let radius = ((area / std::f32::consts::PI).sqrt() * 1.8).clamp(6.0, max_rad);
    Some(LedRoi {
        cx,
        cy,
        radius,
        peak_delta,
    })
}

pub fn measure_roi_color(frame: &RgbImage, dark_ref: &RgbImage, roi: &LedRoi) -> RoiSample {
    let (w, h) = frame.dimensions();
    let x0 = (roi.cx - roi.radius).floor().max(0.0) as u32;
    let y0 = (roi.cy - roi.radius).floor().max(0.0) as u32;
    let x1 = (roi.cx + roi.radius).ceil().min((w - 1) as f32) as u32;
    let y1 = (roi.cy + roi.radius).ceil().min((h - 1) as f32) as u32;
    let r_sq = roi.radius * roi.radius;

    let mut count = 0.0f32;
    let mut mag_sum = 0.0f32;
    let mut peak_delta = 0.0f32;
    let mut dr_sum = 0.0f32;
    let mut dg_sum = 0.0f32;
    let mut db_sum = 0.0f32;
    let mut cos_sum = 0.0f32;
    let mut sin_sum = 0.0f32;
    let mut hue_w_sum = 0.0f32;
    let mut sat_num = 0.0f32;

    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 - roi.cx;
            let dy = y as f32 - roi.cy;
            if dx * dx + dy * dy > r_sq {
                continue;
            }
            let p = frame.get_pixel(x, y);
            let d = dark_ref.get_pixel(x, y);
            let dr = (p[0] as f32 - d[0] as f32).max(0.0);
            let dg = (p[1] as f32 - d[1] as f32).max(0.0);
            let db = (p[2] as f32 - d[2] as f32).max(0.0);
            let mag = (dr * dr + dg * dg + db * db).sqrt();

            count += 1.0;
            mag_sum += mag;
            peak_delta = peak_delta.max(mag);
            dr_sum += dr;
            dg_sum += dg;
            db_sum += db;

            if mag > 4.0 {
                let (hue, sat, _) = rgb_to_hsv(dr, dg, db);
                let is_clipped = p[0] >= 250 && p[1] >= 250 && p[2] >= 250;
                let clip_factor = if is_clipped { 0.05 } else { 1.0 };
                let w_hue = mag * sat * clip_factor;
                let rad = hue.to_radians();
                cos_sum += w_hue * rad.cos();
                sin_sum += w_hue * rad.sin();
                hue_w_sum += w_hue;
                sat_num += mag * sat;
            }
        }
    }

    let denom = count.max(1.0);
    let dr_mean = dr_sum / denom;
    let dg_mean = dg_sum / denom;
    let db_mean = db_sum / denom;
    let hue_deg = if hue_w_sum > 1e-4 {
        sin_sum.atan2(cos_sum).to_degrees().rem_euclid(360.0)
    } else {
        rgb_to_hsv(dr_mean, dg_mean, db_mean).0
    };
    let sat = if mag_sum > 1e-4 {
        (sat_num / mag_sum).clamp(0.0, 1.0)
    } else {
        0.0
    };

    RoiSample {
        energy: mag_sum / denom,
        peak_delta,
        hue_deg,
        sat,
        dr_mean,
        dg_mean,
        db_mean,
    }
}

pub fn classify_matrix_samples(samples: &[RoiSample]) -> Vec<String> {
    if samples.is_empty() {
        return Vec::new();
    }
    let max_energy = samples.iter().map(|s| s.energy).fold(0.0f32, f32::max);
    let off_energy_thresh = 10.0f32.max(max_energy * 0.12);

    let mut base_labels = Vec::with_capacity(samples.len());
    let mut max_red_energy = 0.0f32;
    let mut max_green_energy = 0.0f32;

    for s in samples {
        if s.energy < off_energy_thresh || s.peak_delta < 22.0 {
            base_labels.push("off");
            continue;
        }
        let h = s.hue_deg.rem_euclid(360.0);
        let family = if s.sat < 0.12 {
            if s.dg_mean >= s.dr_mean * 1.15 {
                "green"
            } else {
                "orange"
            }
        } else if !(18.0..335.0).contains(&h) {
            "red"
        } else if h <= 55.0 {
            "orange"
        } else if h <= 98.0 {
            "lime"
        } else if h <= 192.0 {
            "green"
        } else if h <= 265.0 {
            "blue"
        } else {
            "magenta"
        };

        if family == "red" {
            max_red_energy = max_red_energy.max(s.energy);
        } else if family == "green" {
            max_green_energy = max_green_energy.max(s.energy);
        }
        base_labels.push(family);
    }

    samples
        .iter()
        .zip(base_labels)
        .map(|(s, fam)| match fam {
            "red" => {
                if max_red_energy > 0.0 && s.energy < 0.62 * max_red_energy {
                    "red_weak".to_string()
                } else {
                    "red_strong".to_string()
                }
            }
            "green" => {
                if max_green_energy > 0.0 && s.energy < 0.55 * max_green_energy {
                    "green_weak".to_string()
                } else {
                    "green".to_string()
                }
            }
            other => other.to_string(),
        })
        .collect()
}

type PinCanonKey = (String, u32, u8, u8);

fn recipe_sort_key(pins: &[LedPinDrive]) -> (usize, isize, Vec<PinCanonKey>) {
    let hiz = pins.iter().filter(|p| p.state == PinDriveState::Hiz).count();
    let active_count = pins.len() as isize - hiz as isize;
    let mut canon: Vec<PinCanonKey> = pins
        .iter()
        .map(|p| {
            let st_ord = match p.state {
                PinDriveState::High => 0,
                PinDriveState::Low => 1,
                PinDriveState::Hiz => 2,
            };
            (p.chip.clone(), p.line, st_ord, p.duty.unwrap_or(100))
        })
        .collect();
    canon.sort();
    (hiz, -active_count, canon)
}

fn color_rank(color: &str) -> (u8, usize, &str) {
    const ORDER: &[&str] = &[
        "green",
        "green_weak",
        "lime",
        "yellow",
        "orange",
        "amber",
        "blue",
        "red_weak",
        "red_strong",
        "off",
        "all_off",
    ];
    let norm = if color == "all_off" { "off" } else { color };
    match ORDER.iter().position(|c| *c == norm) {
        Some(idx) => (0, idx, norm),
        None => (1, 999, norm),
    }
}

pub fn synthesize_presets_from_vision(
    observations: &[(LedGroup, String, Vec<LedPinDrive>)],
    emit_all_off: bool,
) -> Vec<LedStatePreset> {
    let mut grouped: BTreeMap<(u8, String), Vec<Vec<LedPinDrive>>> = BTreeMap::new();
    for (grp, clr, pins) in observations {
        let clr_norm = clr.trim().to_ascii_lowercase();
        if clr_norm.is_empty() || pins.is_empty() {
            continue;
        }
        let grp_ord = match grp {
            LedGroup::Power => 0,
            LedGroup::Net => 1,
            LedGroup::All => 2,
        };
        grouped
            .entry((grp_ord, clr_norm))
            .or_default()
            .push(pins.clone());
    }

    let mut entries: Vec<_> = grouped.into_iter().collect();
    entries.sort_by(|a, b| {
        a.0 .0
            .cmp(&b.0 .0)
            .then_with(|| color_rank(&a.0 .1).cmp(&color_rank(&b.0 .1)))
    });

    let mut out = Vec::new();
    let mut power_off_pins: Option<Vec<LedPinDrive>> = None;
    let mut net_off_pins: Option<Vec<LedPinDrive>> = None;

    for ((grp_ord, clr), mut recipes) in entries {
        recipes.sort_by_key(|p| recipe_sort_key(p));
        let best = recipes.into_iter().next().unwrap_or_default();
        if best.is_empty() {
            continue;
        }
        match grp_ord {
            0 => {
                let name = if clr == "off" {
                    power_off_pins = Some(best.clone());
                    "power_off".to_string()
                } else {
                    clr.clone()
                };
                out.push(LedStatePreset {
                    name,
                    group: LedGroup::Power,
                    color: clr.clone(),
                    description: format!("Estado '{clr}' detectado via camera na janela Power"),
                    pins: best,
                });
            }
            1 => {
                let name = if clr.starts_with("net_") {
                    clr.clone()
                } else {
                    format!("net_{clr}")
                };
                let pure_color = clr.strip_prefix("net_").unwrap_or(&clr).to_string();
                if pure_color == "off" {
                    net_off_pins = Some(best.clone());
                }
                out.push(LedStatePreset {
                    name,
                    group: LedGroup::Net,
                    color: pure_color.clone(),
                    description: format!("Estado '{pure_color}' detectado via camera na janela Net"),
                    pins: best,
                });
            }
            _ => {
                out.push(LedStatePreset {
                    name: if clr == "off" || clr == "all_off" {
                        "off".to_string()
                    } else {
                        clr.clone()
                    },
                    group: LedGroup::All,
                    color: if clr == "off" {
                        "all_off".to_string()
                    } else {
                        clr
                    },
                    description: "Estado global detectado via camera".to_string(),
                    pins: best,
                });
            }
        }
    }

    if emit_all_off && !out.iter().any(|s| s.group == LedGroup::All && s.name == "off") {
        let mut combined = Vec::new();
        for src in power_off_pins.into_iter().flatten().chain(net_off_pins.into_iter().flatten()) {
            if let Some(pos) = combined
                .iter()
                .position(|x: &LedPinDrive| x.chip == src.chip && x.line == src.line)
            {
                combined[pos] = src;
            } else {
                combined.push(src);
            }
        }
        if !combined.is_empty() {
            out.push(LedStatePreset {
                name: "off".to_string(),
                group: LedGroup::All,
                color: "all_off".to_string(),
                description: "Apaga completamente todos os LEDs (Power e Net)".to_string(),
                pins: combined,
            });
        }
    }

    out
}

#[derive(Debug, Deserialize)]
struct RpcReady {
    ready: bool,
    #[serde(default)]
    version: String,
}

#[derive(Debug, Deserialize)]
struct ElectricalProbeItem {
    chip: String,
    line: u32,
    #[serde(default)]
    rk: String,
    #[serde(default)]
    signature: String,
    #[serde(default)]
    electrical_score: i32,
    #[serde(default)]
    priority_score: i32,
}

struct GpioRpcClient {
    child: Child,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
}

impl GpioRpcClient {
    fn connect(host: &str, cfg: &DeviceConfig) -> Result<Self> {
        let remote_cmd = if cfg.user == "root" {
            "/usr/bin/python3 -u /usr/local/bin/btv-led-ctl --gpio-rpc".to_string()
        } else {
            let pw = cfg.ssh_password.replace('\'', "'\\''");
            format!(
                "sudo -n true 2>/dev/null || printf '%s\\n' '{pw}' | sudo -S -v 2>/dev/null; exec sudo -n /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --gpio-rpc"
            )
        };
        let mut child = spawn_ssh_stdio(host, cfg, &remote_cmd)?;
        let stdin = child.stdin.take().context("Missing SSH RPC stdin pipe")?;
        let stdout = child.stdout.take().context("Missing SSH RPC stdout pipe")?;
        let mut reader = BufReader::new(stdout);

        let mut banner = String::new();
        reader.read_line(&mut banner)?;
        let parsed: RpcReady = serde_json::from_str(banner.trim()).with_context(|| {
            let err_msg = child
                .stderr
                .take()
                .map(|mut s| {
                    let mut buf = String::new();
                    let _ = s.read_to_string(&mut buf);
                    buf
                })
                .unwrap_or_default();
            format!(
                "Invalid RPC handshake from btv-led-ctl --gpio-rpc: '{}' (stderr: {})",
                banner.trim(),
                err_msg.trim()
            )
        })?;
        if !parsed.ready {
            bail!("btv-led-ctl --gpio-rpc reported ready=false");
        }
        let _ = parsed.version;
        Ok(Self {
            child,
            stdin: Some(stdin),
            reader,
        })
    }

    fn call(&mut self, req: &Value) -> Result<Value> {
        let stdin = self.stdin.as_mut().context("RPC stdin already closed")?;
        let line = serde_json::to_string(req)?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;

        let mut resp_line = String::new();
        let n = self.reader.read_line(&mut resp_line)?;
        if n == 0 {
            bail!("Unexpected EOF from btv-led-ctl --gpio-rpc");
        }
        let val: Value = serde_json::from_str(resp_line.trim())
            .with_context(|| format!("Invalid JSON response from GPIO RPC: '{}'", resp_line.trim()))?;
        if !val.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let err = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown RPC failure");
            bail!("GPIO RPC error: {err}");
        }
        Ok(val)
    }

    fn set_pins(&mut self, pins: &[LedPinDrive], release_others: bool) -> Result<()> {
        let json_pins: Vec<Value> = pins
            .iter()
            .map(|p| {
                let mut obj = json!({
                    "chip": p.chip,
                    "line": p.line,
                    "state": p.state.as_str(),
                });
                if let Some(d) = p.duty {
                    obj["duty"] = json!(d);
                }
                obj
            })
            .collect();
        self.call(&json!({
            "op": "set",
            "pins": json_pins,
            "release_others": release_others,
        }))?;
        Ok(())
    }

    fn release_all(&mut self) -> Result<()> {
        self.call(&json!({ "op": "release_all" }))?;
        Ok(())
    }

    fn probe_electrical(&mut self, all_free: bool) -> Result<Vec<ElectricalProbeItem>> {
        let val = self.call(&json!({
            "op": "probe_electrical",
            "all_free": all_free,
        }))?;
        let items: Vec<ElectricalProbeItem> = serde_json::from_value(
            val.get("probed").cloned().unwrap_or_else(|| json!([])),
        )?;
        Ok(items)
    }

    fn close(mut self) {
        if self.stdin.is_some() {
            let _ = self.call(&json!({ "op": "quit" }));
            self.stdin.take();
        }
        let _ = self.child.wait();
    }
}

impl Drop for GpioRpcClient {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"{\"op\":\"quit\"}\n");
            let _ = stdin.flush();
        }
        let _ = self.child.wait();
    }
}

fn format_pins_short(pins: &[LedPinDrive]) -> String {
    pins.iter()
        .map(|p| format!("{}:{}={}", p.chip, p.line, p.state.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn generate_tristate_combos(pins: &[(String, u32)], allow_hiz: bool) -> Vec<Vec<LedPinDrive>> {
    let states: &[PinDriveState] = if allow_hiz {
        &[PinDriveState::High, PinDriveState::Low, PinDriveState::Hiz]
    } else {
        &[PinDriveState::High, PinDriveState::Low]
    };
    let mut combos = vec![Vec::with_capacity(pins.len())];
    for (chip, line) in pins {
        let mut next = Vec::with_capacity(combos.len() * states.len());
        for prefix in &combos {
            for &st in states {
                let mut row = prefix.clone();
                row.push(LedPinDrive {
                    chip: chip.clone(),
                    line: *line,
                    state: st,
                    duty: None,
                });
                next.push(row);
            }
        }
        combos = next;
    }
    combos
}

struct RoiCluster {
    cx: f32,
    cy: f32,
    pins: Vec<(String, u32)>,
}

fn assign_windows_to_clusters(
    ctx: &AppContext,
    clusters: Vec<RoiCluster>,
    target_window: &str,
) -> Vec<(LedGroup, Vec<(String, u32)>)> {
    if clusters.is_empty() {
        return Vec::new();
    }
    if target_window == "net" {
        let all_pins: Vec<(String, u32)> = clusters
            .into_iter()
            .max_by_key(|c| c.pins.len())
            .map(|c| c.pins)
            .unwrap_or_default();
        return vec![(LedGroup::Net, all_pins)];
    }
    if target_window == "power" {
        let all_pins: Vec<(String, u32)> = clusters
            .into_iter()
            .max_by_key(|c| c.pins.len())
            .map(|c| c.pins)
            .unwrap_or_default();
        return vec![(LedGroup::Power, all_pins)];
    }

    let power_anchors: HashSet<(&str, u32)> = ctx
        .board
        .leds
        .iter()
        .filter(|l| matches!(l.role, LedRole::PowerOk | LedRole::PowerStandby))
        .map(|l| (l.chip.as_str(), l.line))
        .collect();
    let net_anchors: HashSet<(&str, u32)> = ctx
        .board
        .leds
        .iter()
        .filter(|l| matches!(l.role, LedRole::NetLink | LedRole::NetErr))
        .map(|l| (l.chip.as_str(), l.line))
        .collect();

    if clusters.len() == 1 {
        let c = clusters.into_iter().next().unwrap();
        let has_net = c
            .pins
            .iter()
            .any(|(ch, ln)| net_anchors.contains(&(ch.as_str(), *ln)));
        let grp = if has_net {
            LedGroup::Net
        } else {
            LedGroup::Power
        };
        return vec![(grp, c.pins)];
    }

    let mut assigned = Vec::new();
    let mut used_groups = HashSet::new();
    let mut remaining = Vec::new();
    for c in clusters {
        let p_hits = c
            .pins
            .iter()
            .filter(|(ch, ln)| power_anchors.contains(&(ch.as_str(), *ln)))
            .count();
        let n_hits = c
            .pins
            .iter()
            .filter(|(ch, ln)| net_anchors.contains(&(ch.as_str(), *ln)))
            .count();
        if p_hits > n_hits && used_groups.insert(LedGroup::Power) {
            assigned.push((LedGroup::Power, c.pins));
        } else if n_hits > p_hits && used_groups.insert(LedGroup::Net) {
            assigned.push((LedGroup::Net, c.pins));
        } else {
            remaining.push(c);
        }
    }

    remaining.sort_by(|a, b| a.cx.total_cmp(&b.cx));
    for c in remaining {
        let grp = if used_groups.insert(LedGroup::Power) {
            LedGroup::Power
        } else if used_groups.insert(LedGroup::Net) {
            LedGroup::Net
        } else {
            continue;
        };
        assigned.push((grp, c.pins));
    }
    assigned
}

pub fn run_camera_calibration(
    ctx: &AppContext,
    opts: &CameraCalibOptions,
    quiet: bool,
) -> Result<(Value, String)> {
    let mut log = String::new();
    let win_norm = opts.window.trim().to_ascii_lowercase();
    if !matches!(win_norm.as_str(), "all" | "power" | "net") {
        bail!("Invalid calibration window '{}'", opts.window);
    }

    let cam_timeout = Duration::from_secs(6);
    let settle = Duration::from_millis(opts.settle_ms.clamp(120, 3000));

    macro_rules! log_line {
        ($($arg:tt)*) => {{
            let msg = format!($($arg)*);
            let _ = writeln!(log, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        }};
    }

    log_line!(
        "=== BTV LED VISION AUTO-CALIBRATE v0.9.0 (window={}, camera={}) ===",
        win_norm,
        opts.camera_url
    );
    let f0 = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);
    thread::sleep(Duration::from_millis(120));
    let f1 = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);
    let (noise_map, img_w, img_h) = compute_delta_map(&[&f0, &f1])?;
    let base_noise = noise_map.iter().copied().fold(0.0f32, f32::max);
    let min_peak = (base_noise * 2.5).clamp(24.0, 95.0);
    log_line!(
        "[camera] Frame {}x{} OK | ruido baseline={:.1} | limiar delta={:.1}",
        img_w,
        img_h,
        base_noise,
        min_peak
    );

    let mut rpc = GpioRpcClient::connect(&opts.host, &ctx.config.device)?;
    rpc.release_all()?;
    thread::sleep(settle);
    let base_frame = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);

    let window_pin_groups: Vec<(LedGroup, Vec<(String, u32)>)> =
        if let Some(ref pins) = opts.explicit_pins
            && matches!(win_norm.as_str(), "power" | "net")
        {
            let grp = if win_norm == "net" {
                LedGroup::Net
            } else {
                LedGroup::Power
            };
            let lbl = pins
                .iter()
                .map(|(c, l)| format!("{c}:{l}"))
                .collect::<Vec<_>>()
                .join(", ");
            log_line!("[descoberta] Usando pinos explicitos ({lbl}) direto na matriz {win_norm}");
            vec![(grp, pins.clone())]
        } else {
            let candidates: Vec<(String, u32, String)> = if let Some(ref pins) = opts.explicit_pins {
                pins.iter()
                    .map(|(c, l)| (c.clone(), *l, "explicit".to_string()))
                    .collect()
            } else {
                let probed = rpc.probe_electrical(opts.all_free)?;
                log_line!("[eletrico] {} candidatos ordenados por carga/pull", probed.len());
                probed
                    .into_iter()
                    .map(|p| {
                        (
                            p.chip,
                            p.line,
                            format!(
                                "{} (prio={}, elec={}, rk={})",
                                p.signature, p.priority_score, p.electrical_score, p.rk
                            ),
                        )
                    })
                    .collect()
            };

            let mut clusters: Vec<RoiCluster> = Vec::new();
            let cluster_dist = (img_w as f32 * 0.08).max(10.0);
            let cluster_dist_sq = cluster_dist * cluster_dist;

            for (chip, line, note) in &candidates {
                let mut probe_frames = vec![base_frame.clone()];
                for st in [PinDriveState::High, PinDriveState::Low, PinDriveState::Hiz] {
                    rpc.set_pins(
                        &[LedPinDrive {
                            chip: chip.clone(),
                            line: *line,
                            state: st,
                            duty: None,
                        }],
                        true,
                    )?;
                    thread::sleep(settle);
                    probe_frames.push(downscale_rgb(
                        &fetch_camera_frame(&opts.camera_url, cam_timeout)?,
                        320,
                    ));
                }
                rpc.release_all()?;
                let refs: Vec<&RgbImage> = probe_frames.iter().collect();
                let (dmap, dw, dh) = compute_delta_map(&refs)?;
                if let Some(roi) = detect_hotspot_roi(&dmap, dw, dh, min_peak) {
                    log_line!(
                        "  [HIT] {chip}:{line} -> ROI ({:.1}, {:.1}) delta={:.1} | {note}",
                        roi.cx,
                        roi.cy,
                        roi.peak_delta
                    );
                    if let Some(existing) = clusters.iter_mut().find(|c| {
                        let dx = c.cx - roi.cx;
                        let dy = c.cy - roi.cy;
                        dx * dx + dy * dy <= cluster_dist_sq
                    }) {
                        existing.pins.push((chip.clone(), *line));
                    } else {
                        clusters.push(RoiCluster {
                            cx: roi.cx,
                            cy: roi.cy,
                            pins: vec![(chip.clone(), *line)],
                        });
                    }
                }
            }
            assign_windows_to_clusters(ctx, clusters, &win_norm)
        };

    if window_pin_groups.is_empty() {
        rpc.close();
        bail!("Nenhum LED alterou a imagem da camera. Verifique enquadramento, brilho e alimentacao da Box.");
    }

    let mut raw_obs: Vec<(LedGroup, String, Vec<LedPinDrive>)> = Vec::new();
    let mut diagnostics: Vec<CameraSampleDiagnostic> = Vec::new();

    for (grp, grp_pins) in &window_pin_groups {
        if grp_pins.is_empty() {
            continue;
        }
        let allow_hiz = grp_pins.len() <= 3;
        let combos = generate_tristate_combos(grp_pins, allow_hiz);
        let grp_name = grp.as_str();
        log_line!(
            "\n--- Matriz Optica [{}] ({} combinacoes em {} pino(s)) ---",
            grp_name.to_ascii_uppercase(),
            combos.len(),
            grp_pins.len()
        );

        let mut frames = Vec::with_capacity(combos.len());
        for combo in &combos {
            rpc.set_pins(combo, false)?;
            thread::sleep(settle);
            frames.push(downscale_rgb(
                &fetch_camera_frame(&opts.camera_url, cam_timeout)?,
                320,
            ));
        }

        let refs: Vec<&RgbImage> = frames.iter().collect();
        let dark_ref = compute_dark_reference(&refs)?;
        let (dmap, dw, dh) = compute_delta_map(&refs)?;
        let roi = detect_hotspot_roi(&dmap, dw, dh, min_peak).with_context(|| {
            format!(
                "Janela '{grp_name}' nao apresentou variacao luminosa suficiente acima de {:.1}",
                min_peak
            )
        })?;
        log_line!(
            "  ROI travada em ({:.1}, {:.1}) raio={:.1}px (pico_delta={:.1})",
            roi.cx,
            roi.cy,
            roi.radius,
            roi.peak_delta
        );

        let samples: Vec<RoiSample> = frames
            .iter()
            .map(|f| measure_roi_color(f, &dark_ref, &roi))
            .collect();
        let labels = classify_matrix_samples(&samples);

        for ((combo, sample), label) in combos.iter().zip(samples.iter()).zip(labels.iter()) {
            let pin_str = format_pins_short(combo);
            log_line!(
                "  [{:28}] H={:5.1} S={:.2} E={:5.1} P={:5.1} => {}",
                pin_str,
                sample.hue_deg,
                sample.sat,
                sample.energy,
                sample.peak_delta,
                label
            );
            diagnostics.push(CameraSampleDiagnostic {
                group: grp_name.to_string(),
                pins: pin_str,
                hue_deg: sample.hue_deg,
                sat: sample.sat,
                energy: sample.energy,
                peak_delta: sample.peak_delta,
                classified: label.clone(),
            });
            raw_obs.push((*grp, label.clone(), combo.clone()));
        }
    }

    rpc.close();

    let synthesized = synthesize_presets_from_vision(&raw_obs, win_norm == "all");
    if synthesized.is_empty() {
        bail!("Nenhum estado valido sintetizado a partir da captura optica.");
    }

    log_line!("\n--- Estados sintetizados ({}) ---", synthesized.len());
    for st in &synthesized {
        log_line!(
            "  [{}] {} (cor={}) -> {}",
            st.group.as_str(),
            st.name,
            st.color,
            format_pins_short(&st.pins)
        );
    }

    let payload = json!({
        "version": "0.9.0",
        "target_window": win_norm,
        "camera_url": opts.camera_url,
        "camera_diagnostics": diagnostics,
        "synthesized_states": synthesized,
    });
    Ok((payload, log))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb};
    use std::io::Cursor;
    use std::net::TcpListener;

    fn paint_led(img: &mut RgbImage, cx: i32, cy: i32, halo_rgb: [u8; 3], peak_scale: f32) {
        let (w, h) = img.dimensions();
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let d = (((x - cx).pow(2) + (y - cy).pow(2)) as f32).sqrt();
                if d <= 9.0 {
                    let p = img.get_pixel_mut(x as u32, y as u32);
                    if d <= 2.2 && peak_scale >= 0.9 {
                        // Simulate blown-out smartphone camera core (pure white center)
                        *p = Rgb([255, 255, 255]);
                    } else {
                        let falloff = ((9.0 - d) / 9.0) * peak_scale;
                        let r = (12.0 + halo_rgb[0] as f32 * falloff).min(255.0) as u8;
                        let g = (12.0 + halo_rgb[1] as f32 * falloff).min(255.0) as u8;
                        let b = (12.0 + halo_rgb[2] as f32 * falloff).min(255.0) as u8;
                        *p = Rgb([r, g, b]);
                    }
                }
            }
        }
    }

    fn base_scene() -> RgbImage {
        let mut img = RgbImage::from_pixel(120, 80, Rgb([12, 12, 14]));
        // Constant bright green Power LED on the left so ROI delta detector must ignore it
        paint_led(&mut img, 28, 40, [0, 235, 20], 1.0);
        img
    }

    #[test]
    fn vision_isolates_moving_roi_and_classifies_blown_out_led_colors() {
        let spec: &[(&str, [u8; 3], f32, bool)] = &[
            ("green", [0, 235, 20], 1.0, false),
            ("lime", [150, 235, 0], 1.0, false),
            ("orange", [240, 120, 0], 1.0, false),
            ("red_weak", [220, 10, 10], 0.35, false),
            ("red_strong", [240, 10, 10], 1.0, false),
            ("off", [0, 0, 0], 0.0, true),
        ];

        let mut frames = Vec::new();
        for &(_, halo, scale, is_off) in spec {
            let mut img = base_scene();
            if !is_off {
                paint_led(&mut img, 84, 40, halo, scale);
            }
            frames.push(img);
        }

        let refs: Vec<&RgbImage> = frames.iter().collect();
        let dark_ref = compute_dark_reference(&refs).unwrap();
        let (dmap, w, h) = compute_delta_map(&refs).unwrap();
        let roi = detect_hotspot_roi(&dmap, w, h, 24.0).expect("Net LED hotspot");

        // Must lock onto the Net LED at x=84 rather than the constant Power LED at x=28
        assert!((roi.cx - 84.0).abs() < 3.0, "roi.cx={}", roi.cx);
        assert!((roi.cy - 40.0).abs() < 3.0, "roi.cy={}", roi.cy);

        let samples: Vec<RoiSample> = frames
            .iter()
            .map(|f| measure_roi_color(f, &dark_ref, &roi))
            .collect();
        let labels = classify_matrix_samples(&samples);
        let expected: Vec<&str> = spec.iter().map(|s| s.0).collect();
        assert_eq!(labels, expected);

        // Cool-emerald white-balance LEDs (hue ~170 deg under phone AWB) stay green, not blue
        let emerald_samples = vec![
            RoiSample {
                energy: 70.0,
                peak_delta: 215.0,
                hue_deg: 170.5,
                sat: 0.95,
                dr_mean: 4.0,
                dg_mean: 60.0,
                db_mean: 35.0,
            },
            RoiSample {
                energy: 68.0,
                peak_delta: 210.0,
                hue_deg: 225.0,
                sat: 0.96,
                dr_mean: 2.0,
                dg_mean: 12.0,
                db_mean: 66.0,
            },
        ];
        assert_eq!(
            classify_matrix_samples(&emerald_samples),
            vec!["green".to_string(), "blue".to_string()]
        );
    }

    #[test]
    fn http_fetch_supports_jpeg_chunked_png_and_mjpeg_streams() {
        let mut src_img = RgbImage::from_pixel(16, 16, Rgb([10, 220, 30]));
        src_img.put_pixel(8, 8, Rgb([255, 255, 255]));

        let mut jpg_bytes = Vec::new();
        image::DynamicImage::ImageRgb8(src_img.clone())
            .write_to(&mut Cursor::new(&mut jpg_bytes), ImageFormat::Jpeg)
            .unwrap();

        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgb8(src_img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();

        // 1. Standard Content-Length JPEG
        let listener_jpg = TcpListener::bind("127.0.0.1:0").unwrap();
        let port_jpg = listener_jpg.local_addr().unwrap().port();
        let j_clone = jpg_bytes.clone();
        let h1 = thread::spawn(move || {
            let (mut sock, _) = listener_jpg.accept().unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                j_clone.len()
            );
            sock.write_all(hdr.as_bytes()).unwrap();
            sock.write_all(&j_clone).unwrap();
        });
        let img1 = fetch_camera_frame(
            &format!("http://127.0.0.1:{port_jpg}/shot.jpg"),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(img1.dimensions(), (16, 16));
        h1.join().unwrap();

        // 2. Chunked Transfer-Encoding PNG
        let listener_png = TcpListener::bind("127.0.0.1:0").unwrap();
        let port_png = listener_png.local_addr().unwrap().port();
        let h2 = thread::spawn(move || {
            let (mut sock, _) = listener_png.accept().unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            sock.write_all(hdr.as_bytes()).unwrap();
            let mid = png_bytes.len() / 2;
            for chunk in [&png_bytes[..mid], &png_bytes[mid..]] {
                let c_hdr = format!("{:x}\r\n", chunk.len());
                sock.write_all(c_hdr.as_bytes()).unwrap();
                sock.write_all(chunk).unwrap();
                sock.write_all(b"\r\n").unwrap();
            }
            sock.write_all(b"0\r\n\r\n").unwrap();
        });
        let img2 = fetch_camera_frame(
            &format!("http://127.0.0.1:{port_png}/shot.png"),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(img2.dimensions(), (16, 16));
        h2.join().unwrap();

        // 3. Multipart MJPEG stream
        let listener_mjpeg = TcpListener::bind("127.0.0.1:0").unwrap();
        let port_mjpeg = listener_mjpeg.local_addr().unwrap().port();
        let h3 = thread::spawn(move || {
            let (mut sock, _) = listener_mjpeg.accept().unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n--frame\r\nContent-Type: image/jpeg\r\n\r\n";
            sock.write_all(hdr.as_bytes()).unwrap();
            sock.write_all(&jpg_bytes).unwrap();
            sock.write_all(b"\r\n--frame\r\n").unwrap();
        });
        let img3 = fetch_camera_frame(
            &format!("http://127.0.0.1:{port_mjpeg}/video"),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(img3.dimensions(), (16, 16));
        h3.join().unwrap();
    }

    #[test]
    fn synthesize_presets_prefers_zero_hiz_and_builds_net_names() {
        let obs = vec![
            (
                LedGroup::Net,
                "green".to_string(),
                vec![
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 9,
                        state: PinDriveState::High,
                        duty: None,
                    },
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 14,
                        state: PinDriveState::Hiz,
                        duty: None,
                    },
                ],
            ),
            (
                LedGroup::Net,
                "green".to_string(),
                vec![
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 9,
                        state: PinDriveState::High,
                        duty: None,
                    },
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 14,
                        state: PinDriveState::Low,
                        duty: None,
                    },
                ],
            ),
            (
                LedGroup::Net,
                "off".to_string(),
                vec![
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 9,
                        state: PinDriveState::Low,
                        duty: None,
                    },
                    LedPinDrive {
                        chip: "gpiochip2".into(),
                        line: 14,
                        state: PinDriveState::Low,
                        duty: None,
                    },
                ],
            ),
        ];
        let presets = synthesize_presets_from_vision(&obs, false);
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].name, "net_green");
        assert_eq!(presets[0].pins[1].state, PinDriveState::Low);
        assert_eq!(presets[1].name, "net_off");
    }
}
