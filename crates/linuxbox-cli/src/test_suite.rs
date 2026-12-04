use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::Local;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, stream_bytes_ssh};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TestSuiteKind {
    All,
    System,
    Desktop,
    Services,
    Leds,
    Linuxtv,
}

impl TestSuiteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::System => "system",
            Self::Desktop => "desktop",
            Self::Services => "services",
            Self::Leds => "leds",
            Self::Linuxtv => "linuxtv",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestCheckResult {
    pub suite: String,
    pub name: String,
    pub passed: bool,
    pub detail: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshTestReport {
    pub host: String,
    pub board: String,
    pub timestamp: String,
    pub passed: usize,
    pub failed: usize,
    pub checks: Vec<TestCheckResult>,
}

#[derive(Debug, Serialize)]
struct RemoteTestSpec {
    user: String,
    hostname: String,
    web_hub_port: u16,
    kodi_jsonrpc_host: String,
    kodi_jsonrpc_port: u16,
    audio_output: String,
    cma_mb: u32,
    suite: String,
    protected_gpios: Vec<String>,
    expected_led_states: Vec<String>,
    expected_default_services: Vec<String>,
}

pub fn build_test_runner_script(spec_json: &str) -> String {
    let spec_hex = hex::encode(spec_json.as_bytes());
    format!(
        r#"#!/usr/bin/env python3
import grp
import http.client
import json
import os
import pwd
import re
import shutil
import signal
import stat
import subprocess
import time

SPEC = json.loads(bytes.fromhex("{spec_hex}").decode("utf-8"))
RESULTS = []


def run_cmd(cmd, timeout=15):
    return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=timeout)


def read_text(path):
    with open(path, "r", encoding="utf-8", errors="ignore") as f:
        return f.read()


def record(suite_name, name, fn):
    t0 = time.monotonic()
    try:
        ok, detail = fn()
        ok = bool(ok)
    except Exception as exc:
        ok = False
        detail = f"exception: {{exc}}"
    ms = int((time.monotonic() - t0) * 1000)
    RESULTS.append({{
        "suite": suite_name,
        "name": name,
        "passed": ok,
        "detail": str(detail),
        "duration_ms": ms,
    }})


def get_ps_lines():
    res = run_cmd(["ps", "-eo", "pid=,user=,args="])
    lines = []
    for raw in res.stdout.splitlines():
        parts = raw.strip().split(None, 2)
        if len(parts) == 3:
            lines.append((parts[0], parts[1], parts[2]))
    return lines


def check_passwd_bash():
    user = SPEC["user"]
    pw = pwd.getpwnam(user)
    ok = pw.pw_shell == "/bin/bash" and os.access("/bin/bash", os.X_OK)
    return ok, f"uid={{pw.pw_uid}} shell={{pw.pw_shell}}"


def check_gnu_toolchain():
    missing = []
    versions = []
    for tool, expect in (("bash", "GNU bash"), ("ls", "GNU coreutils"), ("grep", "GNU grep")):
        p = shutil.which(tool)
        if not p:
            missing.append(tool)
            continue
        r = run_cmd([tool, "--version"])
        first = (r.stdout or r.stderr).splitlines()[0] if (r.stdout or r.stderr) else ""
        if expect not in first:
            missing.append(f"{{tool}}(not {{expect}}: {{first}})")
        else:
            versions.append(first)
    for req_bin in ("su-exec", "sudo"):
        if not shutil.which(req_bin):
            missing.append(req_bin)
    if missing:
        return False, "missing/mismatch: " + ", ".join(missing)
    return True, "; ".join(versions[:2])


def check_dir_permissions():
    bad = []
    for d in ("/etc/X11", "/etc/X11/xorg.conf.d", "/etc/init.d"):
        if not os.path.isdir(d):
            bad.append(f"{{d}}:missing")
            continue
        mode = stat.S_IMODE(os.stat(d).st_mode)
        if (mode & 0o755) != 0o755:
            bad.append(f"{{d}}:mode={{oct(mode)}}")
    return len(bad) == 0, ("all >= 0755" if not bad else ", ".join(bad))


def check_home_ownership():
    user = SPEC["user"]
    pw = pwd.getpwnam(user)
    home = pw.pw_dir
    st_home = os.stat(home)
    issues = []
    if st_home.st_uid != pw.pw_uid or st_home.st_gid != pw.pw_gid:
        issues.append(f"{{home}} uid={{st_home.st_uid}} gid={{st_home.st_gid}}")
    xauth = os.path.join(home, ".Xauthority")
    if os.path.exists(xauth):
        st_x = os.stat(xauth)
        if st_x.st_uid != pw.pw_uid:
            issues.append(f".Xauthority uid={{st_x.st_uid}}")
    return len(issues) == 0, (f"{{home}} uid={{pw.pw_uid}}" if not issues else "; ".join(issues))


def check_kernel_memory():
    oom = read_text("/proc/sys/vm/oom_kill_allocating_task").strip()
    swaps = read_text("/proc/swaps")
    ok = (oom == "0") and ("zram" in swaps)
    return ok, f"oom_kill_allocating_task={{oom}}, zram_swap={{'zram' in swaps}}"


def check_openrc_clean():
    boot_ok = os.path.exists("/etc/runlevels/boot/box-performance")
    early_ok = os.path.exists("/etc/runlevels/sysinit/leds-early")
    ready_ok = os.path.exists("/etc/runlevels/default/boot-ready")
    default_conflict = os.path.exists("/etc/runlevels/default/box-performance")
    deptree_live = read_text("/run/openrc/deptree")
    deptree_cache = read_text("/var/cache/rc/deptree")
    required_svcs = [
        svc
        for svc in ("leds-early", "boot-ready")
        if os.path.exists(f"/etc/init.d/{{svc}}")
    ]
    deptree_ok = all(
        (svc in deptree_live) and ((not deptree_cache) or (svc in deptree_cache))
        for svc in required_svcs
    )
    st = run_cmd(["rc-service", "box-performance", "status"])
    started = st.returncode == 0 and "started" in (st.stdout + st.stderr)
    power_state = read_text("/run/linuxbox_power_state").strip()
    not_stuck_booting = power_state != "booting"
    ok = (
        boot_ok
        and early_ok
        and ready_ok
        and (not default_conflict)
        and deptree_ok
        and started
        and not_stuck_booting
    )
    return ok, (
        f"boot={{boot_ok}} early={{early_ok}} ready={{ready_ok}} "
        f"default_conflict={{default_conflict}} deptree_ok={{deptree_ok}} "
        f"status_rc={{st.returncode}} power_state={{power_state}}"
    )


def check_no_bloat_daemons():
    expected = set(SPEC.get("expected_default_services", []))
    disallowed = ("sleep-inhibitor", "haveged", "mpd", "shairport-sync", "mosquitto")
    ps_rows = get_ps_lines()
    active = []
    for name in disallowed:
        if name in expected:
            continue
        if any(
            (args.split() and os.path.basename(args.split()[0]) == name) or (f"/{{name}}" in args)
            for _, _, args in ps_rows
        ):
            active.append(name)
    return len(active) == 0, ("none" if not active else "running=" + ",".join(active))


def check_clock_valid():
    lt = time.gmtime()
    ok = lt.tm_year >= 2026
    return ok, time.strftime("%Y-%m-%dT%H:%M:%SZ", lt)


def check_asound_default():
    path = "/etc/asound.conf"
    card = SPEC.get("audio_output", "HDMI")
    if not os.path.exists(path):
        return False, "missing /etc/asound.conf"
    raw = read_text(path)
    ok = f"CARD={{card}}" in raw and f"card {{card}}" in raw
    return ok, f"asound={{card}} found={{ok}}"


def check_etc_linuxbox_ownership():
    bad = []
    for p in (
        "/etc/linuxbox/leds.conf",
        "/etc/linuxbox/runtime.env",
        "/etc/linuxbox/constants.json",
        "/etc/linuxbox/i18n.json",
        "/etc/linuxbox/ir-actions.json",
        "/etc/linuxbox/profiles.json",
        "/etc/chrony/chrony.conf",
        "/usr/local/bin/led-ctl",
    ):
        if not os.path.exists(p):
            bad.append(f"{{p}}:missing")
            continue
        st = os.stat(p)
        if st.st_uid != 0 or st.st_gid != 0:
            bad.append(f"{{p}}:uid={{st.st_uid}},gid={{st.st_gid}}")
    for jp in ("/etc/linuxbox/constants.json", "/etc/linuxbox/i18n.json"):
        if os.path.exists(jp):
            try:
                json.load(open(jp, encoding="utf-8"))
            except Exception as exc:
                bad.append(f"{{jp}}:invalid_json:{{exc}}")
    return len(bad) == 0, ("root:root ok" if not bad else "; ".join(bad))


def check_ota_tmp_clean():
    leftovers = [p for p in ("/tmp/linuxbox_ota", "/run/linuxbox-ota.lock", "/tmp/btv_ota", "/run/btv-ota.lock") if os.path.exists(p)]
    return len(leftovers) == 0, ("clean" if not leftovers else "leftover=" + ",".join(leftovers))


def check_eth0_no_apipa_conflict():
    res = run_cmd(["ip", "-4", "-o", "addr", "show", "dev", "eth0"])
    addrs = []
    for ln in res.stdout.splitlines():
        parts = ln.split()
        if "inet" in parts:
            idx = parts.index("inet")
            if idx + 1 < len(parts):
                addrs.append(parts[idx + 1])
    has_lan = any(not a.startswith("169.254.") and not a.startswith("127.") for a in addrs)
    has_apipa = any(a.startswith("169.254.") for a in addrs)
    ps_rows = get_ps_lines()
    nm_running = any(
        os.path.basename(args.split()[0]) == "NetworkManager"
        for _, _, args in ps_rows
        if args.split()
    )
    dhcpcd_running = any(
        os.path.basename(args.split()[0].rstrip(":")) == "dhcpcd"
        for _, _, args in ps_rows
        if args.split()
    )
    legacy_nm = os.path.exists("/etc/NetworkManager/conf.d/10-btv-wifi-dhcp.conf")
    ok = (not (has_lan and has_apipa)) and (not (nm_running and dhcpcd_running)) and (not legacy_nm)
    detail = ", ".join(addrs) if addrs else "no ipv4"
    detail += f" | nm={{nm_running}} dhcpcd={{dhcpcd_running}} legacy_nm={{legacy_nm}}"
    return ok, detail


def check_xwrapper_readable():
    res = run_cmd(["su-exec", SPEC["user"], "cat", "/etc/X11/Xwrapper.config"])
    ok = res.returncode == 0 and "allowed_users=anybody" in res.stdout
    return ok, ("readable as " + SPEC["user"] if ok else f"rc={{res.returncode}} err={{res.stderr.strip()}}")


def check_xorg_running():
    ps_rows = get_ps_lines()
    has_xorg = any("Xorg" in args for _, _, args in ps_rows)
    sock = "/tmp/.X11-unix/X0"
    has_sock = os.path.exists(sock) and stat.S_ISSOCK(os.stat(sock).st_mode)
    return (has_xorg and has_sock), f"xorg={{has_xorg}} socket_X0={{has_sock}}"


def check_wm_non_root():
    user = SPEC["user"]
    ps_rows = get_ps_lines()
    found = {{}}
    for _, u, args in ps_rows:
        exe = args.split()[0] if args else ""
        base = os.path.basename(exe)
        if base == "e16":
            found.setdefault("e16", []).append(u)
        elif base == "tint2":
            found.setdefault("tint2", []).append(u)
        elif "dbus-daemon" in base and "--session" in args:
            found.setdefault("dbus-session", []).append(u)
    missing = [k for k in ("e16", "tint2", "dbus-session") if k not in found]
    wrong_user = [f"{{k}}={{us}}" for k, us in found.items() if any(u != user for u in us)]
    ok = (not missing) and (not wrong_user)
    detail = ", ".join(f"{{k}}={{us}}" for k, us in sorted(found.items()))
    if missing:
        detail = f"missing={{missing}} " + detail
    if wrong_user:
        detail = f"wrong_user={{wrong_user}} " + detail
    return ok, detail.strip()


def find_browser_pids():
    pids = set()
    for pid_s, _, args in get_ps_lines():
        if any(b in args for b in ("firefox-esr", "firefox", "chromium", "netsurf")):
            try:
                pids.add(int(pid_s))
            except ValueError:
                pass
    return pids


def check_browser_launch():
    user = SPEC["user"]
    pw = pwd.getpwnam(user)
    port = SPEC["web_hub_port"]
    log_path = "/tmp/linuxbox-browser.log"
    pre_len = os.path.getsize(log_path) if os.path.exists(log_path) else 0
    pre_pids = find_browser_pids()

    env_cmd = [
        "su-exec", user, "env",
        "DISPLAY=:0",
        f"XAUTHORITY={{pw.pw_dir}}/.Xauthority",
        f"XDG_RUNTIME_DIR=/tmp/linuxbox-runtime-{{pw.pw_uid}}",
        f"HOME={{pw.pw_dir}}",
        "/usr/local/bin/open-url",
        f"http://127.0.0.1:{{port}}/clock",
    ]
    res = run_cmd(env_cmd, timeout=25)
    time.sleep(3.0)
    post_pids = find_browser_pids()
    new_pids = sorted(post_pids - pre_pids)

    new_log = ""
    if os.path.exists(log_path):
        with open(log_path, "r", encoding="utf-8", errors="ignore") as f:
            if os.path.getsize(log_path) >= pre_len:
                f.seek(pre_len)
            new_log = f.read()

    for npid in new_pids:
        try:
            os.kill(npid, signal.SIGTERM)
        except OSError:
            pass
    if new_pids:
        time.sleep(0.5)

    ok = (
        res.returncode == 0
        and ("iniciado com sucesso" in new_log or "concluiu com codigo 0" in new_log)
        and "FALHA:" not in new_log
        and "ERRO:" not in new_log
    )
    last_line = new_log.strip().splitlines()[-1] if new_log.strip() else "(no new log)"
    return ok, f"rc={{res.returncode}} new_pids={{new_pids}} | {{last_line}}"


def check_web_hub_head_get():
    port = SPEC["web_hub_port"]
    statuses = []
    for method, path in (("HEAD", "/"), ("GET", "/"), ("GET", "/clock"), ("GET", "/leds"), ("GET", "/api/leds")):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=4)
        conn.request(method, path)
        resp = conn.getresponse()
        resp.read()
        statuses.append((method, path, resp.status))
        conn.close()
    ok = all(s == 200 for _, _, s in statuses)
    return ok, ", ".join(f"{{m}} {{p}}={{s}}" for m, p, s in statuses)


def check_web_hub_csrf():
    port = SPEC["web_hub_port"]
    results = []
    for path, body, ctype in (
        ("/action", "op=theme_next", "application/x-www-form-urlencoded"),
        ("/api/leds", "{{}}", "application/json"),
    ):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=4)
        conn.request("POST", path, body=body, headers={{"Content-Type": ctype}})
        resp = conn.getresponse()
        resp.read()
        conn.close()
        results.append((path, resp.status))
    ok = all(st == 403 for _, st in results)
    return ok, ", ".join(f"POST {{p}}->{{st}}" for p, st in results)


def check_ir_daemon():
    ps_rows = get_ps_lines()
    has_rust = any(("linuxbox-daemon" in args and "ir-daemon" in args) for _, _, args in ps_rows)
    has_py = any("ir-mouse-daemon" in args for _, _, args in ps_rows)
    has_proc = has_rust or has_py
    engine = "rust" if has_rust else ("python" if has_py else "none")
    st = run_cmd(["rc-service", "ir-remote", "status"])
    ok = has_proc and st.returncode == 0
    return ok, f"proc={{has_proc}} engine={{engine}} rc_status={{st.returncode}}"


def check_ir_actions_loaded():
    path = "/etc/linuxbox/ir-actions.json"
    if not os.path.exists(path):
        return False, "missing /etc/linuxbox/ir-actions.json"
    try:
        data = json.loads(read_text(path))
    except Exception as exc:
        return False, f"invalid json: {{exc}}"
    has_modes = isinstance(data.get("linuxtv"), dict) and isinstance(data.get("pcbox"), dict)
    ps_rows = get_ps_lines()
    has_rust = any(("linuxbox-daemon" in args and "ir-daemon" in args) for _, _, args in ps_rows)
    has_py = any("ir-mouse-daemon" in args for _, _, args in ps_rows)
    has_proc = has_rust or has_py
    ok = has_modes and has_proc
    return ok, f"modes_ok={{has_modes}} ir_proc={{has_proc}}"


def check_hdmi_connected():
    p = "/sys/class/drm/card0-HDMI-A-1/status"
    if not os.path.exists(p):
        return False, "missing " + p
    st = read_text(p).strip()
    return st == "connected", f"card0-HDMI-A-1={{st}}"


def check_chronyd_running():
    conf = "/etc/chrony/chrony.conf"
    conf_ok = os.path.exists(conf) and os.path.getsize(conf) > 0
    st = run_cmd(["rc-service", "chronyd", "status"])
    started = st.returncode == 0 and "started" in (st.stdout + st.stderr)
    has_proc = any(
        os.path.basename(args.split()[0]) == "chronyd"
        for _, _, args in get_ps_lines()
        if args.split()
    )
    ok = conf_ok and started and has_proc
    return ok, f"conf_ok={{conf_ok}} rc_started={{started}} proc={{has_proc}}"


def check_default_services_healthy():
    expected = SPEC.get("expected_default_services", [])
    unhealthy = []
    checked = []
    skipped = []
    for svc in expected:
        if not os.path.exists(f"/etc/init.d/{{svc}}"):
            skipped.append(svc)
            continue
        linked = os.path.exists(f"/etc/runlevels/default/{{svc}}")
        st = run_cmd(["rc-service", svc, "status"])
        started = st.returncode == 0 and "started" in (st.stdout + st.stderr)
        checked.append(svc)
        if not linked or not started:
            unhealthy.append(f"{{svc}}(linked={{linked}},rc={{st.returncode}})")
    ok = len(unhealthy) == 0
    detail = f"ok={{len(checked)}} skipped={{skipped}}"
    if unhealthy:
        detail += " unhealthy=" + ",".join(unhealthy)
    return ok, detail


def check_led_daemon():
    ps_rows = get_ps_lines()
    has_rust = any(("linuxbox-daemon" in args and "led-daemon" in args) for _, _, args in ps_rows)
    has_py = any("led-ctl --daemon" in args for _, _, args in ps_rows)
    has_proc = has_rust or has_py
    engine = "rust" if has_rust else ("python" if has_py else "none")
    pid_ok = False
    if os.path.exists("/run/linuxbox-led-ctl.pid"):
        pid_txt = read_text("/run/linuxbox-led-ctl.pid").strip()
        pid_ok = pid_txt.isdigit() and os.path.exists(f"/proc/{{pid_txt}}")
    has_lb_overlay = os.path.isdir("/sys/class/leds") and any(
        n.startswith(("linuxbox:", "btv:")) for n in os.listdir("/sys/class/leds")
    )
    kernel_working_unbound = has_lb_overlay or (not os.path.exists("/sys/bus/platform/drivers/leds-gpio/gpio-leds"))
    ok = has_proc and pid_ok and kernel_working_unbound
    return ok, f"proc={{has_proc}} engine={{engine}} pidfile_alive={{pid_ok}} kernel_working_unbound={{kernel_working_unbound}}"


def check_protected_gpios():
    raw = read_text("/sys/kernel/debug/gpio")
    cur_chip = None
    violations = []
    protected = set(SPEC["protected_gpios"])
    for line in raw.splitlines():
        hm = re.match(r"^(gpiochip\d+):", line.strip())
        if hm:
            cur_chip = hm.group(1)
            continue
        lm = re.match(r"^\s*gpio-(\d+)\s+\([^|]*\|([^)]*)\)", line)
        if cur_chip and lm:
            pin_key = f"{{cur_chip}}:{{int(lm.group(1))}}"
            cons = lm.group(2).strip()
            if pin_key in protected and cons in ("linuxbox-led", "btv-led"):
                violations.append(pin_key)
    return len(violations) == 0, ("protected untouched" if not violations else "violations: " + ", ".join(violations))


def check_pinmux_pruning():
    res = run_cmd(["/usr/bin/python3", "/usr/local/bin/led-ctl", "--inspect-json"])
    if res.returncode != 0:
        return False, f"rc={{res.returncode}} {{res.stderr.strip()}}"
    data = json.loads(res.stdout)
    protected = set(SPEC["protected_gpios"])
    leaked = []
    for bucket in ("known_led_candidates", "free_unclaimed"):
        for item in data.get(bucket, []):
            key = f"{{item['chip']}}:{{item['line']}}"
            if key in protected:
                leaked.append(key)
    cand_count = len(data.get("known_led_candidates", []))
    ok = (cand_count > 0) and (not leaked)
    return ok, f"known_candidates={{cand_count}} mux_pruned={{len(data.get('mux_claimed', []))}} leaked={{leaked}}"


def check_electrical_readback():
    res = run_cmd(["/usr/bin/python3", "/usr/local/bin/led-ctl", "--verify-electrical"], timeout=30)
    data = json.loads(res.stdout.strip()) if res.stdout.strip() else {{}}
    checked_names = {{s["state"] for s in data.get("states_checked", [])}}
    missing = [n for n in SPEC["expected_led_states"] if n not in checked_names]
    ok = res.returncode == 0 and bool(data.get("ok")) and (not missing)
    detail = f"checked={{sorted(checked_names)}}"
    if missing:
        detail += f" missing={{missing}}"
    if data.get("errors"):
        detail += f" errors={{data['errors']}}"
    return ok, detail


def check_session_mode_linuxtv():
    user = SPEC["user"]
    mode = read_text("/run/linuxbox-session-mode").strip().lower() if os.path.exists("/run/linuxbox-session-mode") else ""
    ps_rows = get_ps_lines()
    kodi_users = [
        u
        for _, u, args in ps_rows
        if args.split() and os.path.basename(args.split()[0]) in ("kodi-gbm", "kodi.bin")
    ]
    xorg_running = any(
        os.path.basename(args.split()[0]) == "Xorg"
        for _, _, args in ps_rows
        if args.split()
    )
    ok = (mode == "linuxtv") and bool(kodi_users) and all(u == user for u in kodi_users) and (not xorg_running)
    return ok, f"mode={{mode}} kodi_users={{kodi_users}} xorg_running={{xorg_running}}"


def check_cma_reserved():
    req_mb = int(SPEC.get("cma_mb", 128))
    meminfo = read_text("/proc/meminfo")
    m = re.search(r"^CmaTotal:\s+(\d+)\s+kB", meminfo, re.MULTILINE)
    cma_kb = int(m.group(1)) if m else 0
    cmdline = read_text("/proc/cmdline")
    has_cmd = f"cma={{req_mb}}M" in cmdline
    ok = (cma_kb >= req_mb * 1024) and has_cmd
    return ok, f"CmaTotal={{cma_kb}}kB req={{req_mb * 1024}}kB cmdline_cma={{has_cmd}}"


def check_gpu_hw_gbm():
    pw = pwd.getpwnam(SPEC["user"])
    log_path = os.path.join(pw.pw_dir, ".kodi", "temp", "kodi.log")
    if not os.path.exists(log_path):
        return False, f"missing {{log_path}}"
    txt = read_text(log_path)
    renderer_lines = [ln.strip() for ln in txt.splitlines() if "GL_RENDERER" in ln]
    hw_tokens = (
        "mali",
        "lima",
        "panfrost",
        "panthor",
        "etnaviv",
        "vc4",
        "v3d",
        "adreno",
        "freedreno",
        "iris",
        "radeonsi",
        "amd",
        "intel",
        "nvidia",
        "virgl",
        "zink",
        "powervr",
    )
    has_hw = any(any(tok in ln.lower() for tok in hw_tokens) for ln in renderer_lines)
    low = txt.lower()
    has_sw = ("llvmpipe" in low) or ("softpipe" in low) or ("swrast" in low)
    ok = has_hw and (not has_sw)
    summary = renderer_lines[-1] if renderer_lines else "no GL_RENDERER in kodi.log"
    return ok, f"{{summary}} | sw_fallback={{has_sw}}"


def check_kodi_jsonrpc_alive():
    rpc_host = SPEC.get("kodi_jsonrpc_host")
    rpc_port = SPEC.get("kodi_jsonrpc_port")
    if (not rpc_host or not rpc_port) and os.path.isfile("/etc/linuxbox/constants.json"):
        try:
            c_net = json.load(open("/etc/linuxbox/constants.json", encoding="utf-8")).get("network", {{}})
            rpc_host = rpc_host or c_net.get("kodi_jsonrpc_host")
            rpc_port = rpc_port or c_net.get("kodi_jsonrpc_port")
        except Exception:
            pass
    if not rpc_host or not rpc_port:
        return False, "missing kodi_jsonrpc_host/port in SPEC and constants.json"
    payload = json.dumps({{"jsonrpc": "2.0", "method": "JSONRPC.Ping", "id": 1}})
    last_err = "no attempts"
    for _ in range(5):
        try:
            conn = http.client.HTTPConnection(str(rpc_host), int(rpc_port), timeout=4)
            conn.request("POST", "/jsonrpc", body=payload, headers={{"Content-Type": "application/json"}})
            resp = conn.getresponse()
            body = resp.read().decode("utf-8", errors="ignore")
            conn.close()
            if resp.status == 200 and "pong" in body.lower():
                return True, f"http={{resp.status}} {{body.strip()}}"
            last_err = f"http={{resp.status}} {{body.strip()}}"
        except Exception as exc:
            last_err = str(exc)
        time.sleep(1.0)
    return False, last_err


def check_widevine_cdm_valid():
    pw = pwd.getpwnam(SPEC["user"])
    cmd = ["/usr/bin/python3", "/usr/local/bin/linuxtv-setup", "--check-only", "--home", pw.pw_dir]
    if os.geteuid() == 0 and shutil.which("su-exec"):
        cmd = ["su-exec", SPEC["user"], *cmd]
    res = run_cmd(cmd, timeout=25)
    out = (res.stdout + " " + res.stderr).strip()
    ok = (res.returncode == 0) and ("CDM_VER=" in out) and ("INIT_4=0" in out)
    return ok, f"rc={{res.returncode}} {{out}}"


def check_streaming_addons_ready():
    pw = pwd.getpwnam(SPEC["user"])
    issues = []
    if not (os.path.islink("/usr/bin/addons") and os.path.realpath("/usr/bin/addons") == "/usr/lib/kodi/addons"):
        issues.append("/usr/bin/addons symlink invalid")
    if not os.path.exists("/etc/linuxbox/sources.json"):
        issues.append("/etc/linuxbox/sources.json missing")
    else:
        st = os.stat("/etc/linuxbox/sources.json")
        if st.st_uid != 0 or st.st_gid != 0:
            issues.append(f"/etc/linuxbox/sources.json owner={{st.st_uid}}:{{st.st_gid}}")
    addons_root = os.path.join(pw.pw_dir, ".kodi", "addons")
    required_addons = (
        "skin.linuxbox",
        "service.linuxbox.accounts",
        "plugin.video.linuxbox.ytfree",
        "resource.language.pt_br",
        "slyguy.disney.plus",
        "plugin.video.netflix",
        "plugin.video.amazon-test",
        "slyguy.max",
        "slyguy.paramount.plus",
        "plugin.video.youtube",
        "slyguy.pluto.tv.provider",
        "slyguy.samsung.tv.plus",
        "slyguy.plex.live",
    )
    missing = [aid for aid in required_addons if not os.path.isdir(os.path.join(addons_root, aid))]
    if missing:
        issues.append("missing_addons=" + ",".join(missing))
    ok = len(issues) == 0
    return ok, ("addons_symlink=ok, sources.json=root:root, 13/13 addons present" if ok else "; ".join(issues))


def check_remote_keymap_and_ir():
    pw = pwd.getpwnam(SPEC["user"])
    km_path = os.path.join(pw.pw_dir, ".kodi", "userdata", "keymaps", "linuxbox_remote.xml")
    has_noop = os.path.exists(km_path) and ("<power>noop</power>" in read_text(km_path))
    user_groups = {{g.gr_name for g in grp.getgrall() if (SPEC["user"] in g.gr_mem) or (g.gr_gid == pw.pw_gid)}}
    missing_groups = [g for g in ("video", "audio", "input") if g not in user_groups]
    ps_rows = get_ps_lines()
    has_ir = any(
        ("linuxbox-daemon" in args and "ir-daemon" in args) or ("ir-mouse-daemon" in args)
        for _, _, args in ps_rows
    )
    st = run_cmd(["rc-service", "ir-remote", "status"])
    ok = has_noop and (not missing_groups) and has_ir and (st.returncode == 0)
    return ok, f"keymap_noop={{has_noop}} missing_groups={{missing_groups}} ir_proc={{has_ir}} rc={{st.returncode}}"


def check_extlinux_boot_menu():
    path = "/extlinux/extlinux.conf"
    if not os.path.exists(path):
        return False, f"missing {{path}}"
    raw = read_text(path)
    req_cma = f"cma={{int(SPEC.get('cma_mb', 128))}}M"
    has_desk = "LABEL PCBox_Desktop" in raw
    has_ltv = "LABEL LinuxTV_Kodi" in raw
    has_cma = req_cma in raw
    ok = has_desk and has_ltv and has_cma
    return ok, f"pcbox_label={{has_desk}} linuxtv_label={{has_ltv}} {{req_cma}}={{has_cma}}"


SUITES = {{
    "system": [
        ("passwd_bash", check_passwd_bash),
        ("gnu_toolchain", check_gnu_toolchain),
        ("dir_permissions", check_dir_permissions),
        ("home_ownership", check_home_ownership),
        ("kernel_memory", check_kernel_memory),
        ("openrc_clean", check_openrc_clean),
        ("no_bloat_daemons", check_no_bloat_daemons),
        ("clock_valid", check_clock_valid),
        ("asound_default", check_asound_default),
        ("etc_linuxbox_ownership", check_etc_linuxbox_ownership),
        ("ota_tmp_clean", check_ota_tmp_clean),
        ("eth0_no_apipa_conflict", check_eth0_no_apipa_conflict),
    ],
    "desktop": [
        ("xwrapper_readable", check_xwrapper_readable),
        ("xorg_running", check_xorg_running),
        ("wm_non_root", check_wm_non_root),
        ("browser_launch", check_browser_launch),
    ],
    "services": [
        ("web_hub_head_get", check_web_hub_head_get),
        ("web_hub_csrf", check_web_hub_csrf),
        ("ir_daemon_running", check_ir_daemon),
        ("ir_actions_loaded", check_ir_actions_loaded),
        ("hdmi_connected", check_hdmi_connected),
        ("chronyd_running", check_chronyd_running),
        ("default_services_healthy", check_default_services_healthy),
    ],
    "leds": [
        ("led_daemon_running", check_led_daemon),
        ("protected_gpios_untouched", check_protected_gpios),
        ("pinmux_pruning_available", check_pinmux_pruning),
        ("electrical_readback", check_electrical_readback),
    ],
    "linuxtv": [
        ("session_mode_linuxtv", check_session_mode_linuxtv),
        ("cma_reserved", check_cma_reserved),
        ("gpu_hw_gbm", check_gpu_hw_gbm),
        ("kodi_jsonrpc_alive", check_kodi_jsonrpc_alive),
        ("widevine_cdm_valid", check_widevine_cdm_valid),
        ("streaming_addons_ready", check_streaming_addons_ready),
        ("remote_keymap_and_ir", check_remote_keymap_and_ir),
        ("ir_actions_loaded", check_ir_actions_loaded),
        ("extlinux_boot_menu", check_extlinux_boot_menu),
    ],
}}

target = SPEC["suite"]
order = ["system", "desktop", "services", "leds"] if target == "all" else [target]
for sname in order:
    for cname, fn in SUITES[sname]:
        record(sname, cname, fn)

print("LINUXBOX_TEST_REPORT_JSON:" + json.dumps(RESULTS))
"#
    )
}

pub fn run_ssh_tests(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    suite: TestSuiteKind,
    json_out: bool,
    out_opt: Option<&Path>,
) -> Result<SshTestReport> {
    run_ssh_tests_with_options(ctx, host_opt, suite, json_out, out_opt, false)
}

pub fn run_ssh_tests_with_options(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    suite: TestSuiteKind,
    json_out: bool,
    out_opt: Option<&Path>,
    quiet: bool,
) -> Result<SshTestReport> {
    let target_ip = match host_opt {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => discover_box_with_options(ctx, None, quiet || json_out)?
            .0
            .unwrap_or_else(|| resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)),
    };

    let spec = RemoteTestSpec {
        user: ctx.config.device.user.clone(),
        hostname: ctx.config.device.hostname.clone(),
        web_hub_port: ctx.config.desktop.web_hub_port,
        kodi_jsonrpc_host: linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_host.clone(),
        kodi_jsonrpc_port: linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_port,
        audio_output: ctx.config.desktop.audio_output.alsa_card().to_string(),
        cma_mb: ctx.board.boot.cma_mb,
        suite: suite.as_str().to_string(),
        protected_gpios: ctx
            .board
            .protected_gpios
            .iter()
            .map(|p| format!("{}:{}", p.chip, p.line))
            .collect(),
        expected_led_states: ctx
            .board
            .led_states
            .iter()
            .map(|s| s.name.clone())
            .collect(),
        expected_default_services: ctx.plan.openrc.default.clone(),
    };
    let spec_json = serde_json::to_string(&spec)?;
    let runner = build_test_runner_script(&spec_json).replace("\r\n", "\n");

    let remote_exec = if ctx.config.device.user == "root" {
        "cat > /tmp/linuxbox_test_runner.py && python3 /tmp/linuxbox_test_runner.py; rc=$?; rm -f /tmp/linuxbox_test_runner.py; exit $rc".to_string()
    } else {
        let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");
        format!(
            "cat > /tmp/linuxbox_test_runner.py && printf '%s\\n' '{pw}' | sudo -S python3 /tmp/linuxbox_test_runner.py; rc=$?; rm -f /tmp/linuxbox_test_runner.py; exit $rc"
        )
    };

    if !json_out && !quiet {
        println!(
            "[test] {} ({}@{} | {})...",
            suite.as_str(),
            ctx.config.device.user,
            target_ip,
            ctx.board.id
        );
    }

    let output = stream_bytes_ssh(&target_ip, &ctx.config.device, runner.as_bytes(), &remote_exec)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let json_line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_TEST_REPORT_JSON:"))
        .with_context(|| {
            format!(
                "Test runner did not emit LINUXBOX_TEST_REPORT_JSON (status={}):\nstdout={stdout}\nstderr={stderr}",
                output.status
            )
        })?;

    let checks: Vec<TestCheckResult> = serde_json::from_str(json_line)
        .context("Failed to parse remote LINUXBOX_TEST_REPORT_JSON")?;
    let passed = checks.iter().filter(|c| c.passed).count();
    let failed = checks.len().saturating_sub(passed);

    let report = SshTestReport {
        host: target_ip.clone(),
        board: ctx.board.id.clone(),
        timestamp: Local::now().to_rfc3339(),
        passed,
        failed,
        checks,
    };

    let report_path: PathBuf = match out_opt {
        Some(p) => {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            p.to_path_buf()
        }
        None => {
            let dir = ctx.root.join(&linuxbox_schema::DEFAULTS.paths.reports_relpath);
            fs::create_dir_all(&dir)?;
            let ts = Local::now().format("%Y%m%d_%H%M%S");
            dir.join(format!("ssh_test_{ts}.json"))
        }
    };
    fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;

    if !quiet {
        if json_out {
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            for c in &report.checks {
                let tag = if c.passed { "PASS" } else { "FAIL" };
                println!(
                    "  [{tag}] {:8} | {:26} | {:4}ms | {}",
                    c.suite, c.name, c.duration_ms, c.detail
                );
            }
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliTestSummary,
                    &[
                        ("passed", &report.passed.to_string()),
                        ("failed", &report.failed.to_string()),
                        ("path", &report_path.display().to_string()),
                    ],
                )
            );
        }
    }

    ctx.state.last_discovered_ip = target_ip;
    ctx.state.last_test_passed = report.passed;
    ctx.state.last_test_failed = report.failed;
    ctx.state.last_test_at = report.timestamp.clone();
    let _ = ctx.save_state();

    if report.failed > 0 {
        bail!("{} SSH test check(s) failed (see '{}')", report.failed, report_path.display());
    }

    Ok(report)
}
