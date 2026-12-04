---
name: linuxbox-skill-orchestrator
description: >-
  Routes any LinuxBox engineering, debugging, board bring-up, release, or audit task to the
  minimum set of relevant skills so context stays small. Use at the start of a LinuxBox task
  when it is unclear which skill applies.
---

# LinuxBox Skill Orchestrator

Read `AGENTS.md` first, then load **only** the skills the task needs.

| Task | Load |
| :-- | :-- |
| Edit SSOT TOML / schemas / i18n, run gates, OTA deploy | `linuxbox-ssot-deploy` |
| New board or remote, hardware probe, IR capture | `linuxbox-board-bringup` |
| LED pin discovery, camera calibration, PWM/dimmer tuning | `linuxbox-led-optical-calibration` |
| Live LinuxTV / Kodi / audio / EDID / IR QA, screenshots | `linuxbox-linuxtv-qa` |
| Kodi accounts, QR, YouTube API, streaming tokens | `linuxbox-kodi-accounts` |
| Build image, flash eMMC, publish release | `linuxbox-firmware-flash` |
| Module splitting, FCIS/MVVM, Rust vs C, LOC/DAG/test rules | `linuxbox-architecture-guardrails` |
| GPIO/eMMC/U-Boot safety, Web Hub/OTA security | `linuxbox-security-and-hardware-guards` |
| Read-only red-team or architecture audit with scoring | `linuxbox-adversarial-auditor` |

## Rules of thumb
1. Hardware safety (`linuxbox-security-and-hardware-guards`) always wins over speed.
2. Prefer one skill plus one `references/` file over loading several skills.
3. Host commands must work in both `pwsh` and `bash`; never rely on WSL for Rust target builds.
4. Finish every change with the gates listed in `linuxbox-ssot-deploy`.
