# LinuxBox — Guía del Usuario (Español)

> Idioma: [English](../../../README.md) · [Português (Brasil)](../pt-BR/README.md) · **Español**

**LinuxBox** (<https://github.com/orgchrono/LinuxBox>) convierte TV Boxes Rockchip RK3228A / RK3228B / RK3229 en un sistema modular **grabado directamente en la eMMC interna** (cero tarjeta SD tras la instalación):

- **Verificado en hardware:** **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)**.
- **Perfiles SSOT incluidos:** **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini**, junto a los perfiles ARM64 **`rk3318-box`**, **`h616-tvbox`** y **`amlogic-s905x3`**.
- **Familia compatible mediante `linuxbox board match` / `board probe`:** **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28** y dispositivos Multi-ARM — ver [**Dispositivos Compatibles (EN)**](../../COMPATIBLE-DEVICES.md).

Con compilación de **rootfs en 3 capas** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`), puedes elegir entre 5 ediciones en [`editions/*.toml`](../../../editions/):

- **`LinuxBox Fusion` *(Por defecto)*:** inicia directamente en **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)** y cambia en ~3 s a **PCBox (`E16 + Web Hub :8080`)** bajo demanda compartiendo una sola partición eMMC.
- **`LinuxBox TV` (~285 MB RAM):** appliance dedicado únicamente a **LinuxTV** (Kodi + streaming + Accounts + Web Hub), sin X11/E16.
- **`PCBox` (~210 MB RAM):** escritorio ligero (E16 + Tint2 + navegador + Web Hub), sin Kodi.
- **`LinuxBox Core` (~75 MB RAM):** base headless OpenRC ultraligera para servidores, NAS, impresión o IoT.
- **`LinuxBox LibreELEC` (~300 MB RAM):** imagen LibreELEC RK322x parcheada con DTB, IR y controlador LED SSOT.

---

## 1. Grabación Directa en eMMC (Sin Tarjeta SD)

```sh
# 1. Genere y valide su configuracion local (linuxbox.toml)
cargo run --release -p linuxbox-cli -- init --edition fusion --board btv-e9-xt-mx5
cargo run --release -p linuxbox-cli -- validate

# 2. Compruebe las fuentes y compile la imagen comprimida en 3 capas
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target fusion --compress

# 3. Grabe directamente en la eMMC por USB Maskrom (puerto OTG)
cargo run --release -p linuxbox-cli -- flash
```

En Windows, `linuxbox flash` orquesta **WSL2 (`usbipd-win`) + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`)** (`VID 2207 / PID 320b`) o **RKDevTool**. Más detalles en [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Máximo Rendimiento (`1080p60` en TV, `720p60` en OBS)

- **Smart TVs / Monitores (`1080p60`):** `linuxtv-init` inspecciona el EDID DRM y activa `1920x1080 @ 60 Hz` automáticamente cuando el pixel clock DTD supera `75000 kHz`.
- **Capturadoras HDMI (Blackmagic `BMD HDMI`):** al detectar `<= 75000 kHz`, selecciona `1280x720 @ 60 Hz` con audio ALSA HDMI fijado en **`48000 Hz`** (`pulseaudio` detenido en modo LinuxTV).
- **Fluidez y ahorro de RAM:** eliminación de daemons innecesarios (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`), `zram` `lz4` (`384 MiB`), `cma=128M`, CPU `schedutil` (`1.2 GHz`), GPU Mali-400 `simple_ondemand` (`50 ms` hasta `500 MHz`), FFmpeg V4L2-Request aislado y búfer de `40 MiB`.

---

## 3. LinuxTV por Defecto, Acceso a PCBox y Streaming

- **Cambiar a PCBox desde LinuxTV (~3 s):** desde el menú principal o menú Energía de `skin.linuxbox` (**Abrir PCBox (Escritorio E16)** / **PCBox (Escritorio)**), el **Web Hub** (`http://box.local:8080`), el botón IR (`BTN_MOUSE` / `KEY_F6`) o `sudo mode-switch pcbox`. Pulsa **TV** (`KEY_TV`) o **Cine** (`KEY_VIDEO`) en PCBox para volver a LinuxTV.
- **Sesiones protegidas:** el despliegue OTA (`linuxbox deploy --host <IP> --skip-packages`) mantiene intactas tus cuentas de **Disney+**, **Netflix** y **YouTube**.
- **Multi-idioma y Kodi Account Router (`service.linuxbox.accounts` + `plugin.video.linuxbox.ytfree`):** interfaz en **Español**, **Português (Brasil)** y **English**, código QR automático offline (`LinuxBoxQR.*`), asistente YouTube API v3 (`/accounts#google` con intercepción de `key.requirement`), **YouTube Libre (Sin API)** y subida de `NFAuthenticationKey.key` (Netflix).

---

## 4. LEDs Frontales, Control IR Dual-Mode y CLI `linuxbox`

- **LEDs PWM (`led-ctl`, dimmer gamma 2.0):** `POWER` verde en PCBox, **lima** en LinuxTV, naranja por alerta térmica (`>= 88 °C`), rojo suave en standby y rojo intenso al apagar; `NET` silencioso en arranque (`--uboot-fdt`) e indicador vivo de red.
- **Botón Power IR:** 1 toque alterna **Standby ↔ Activo**; 3 toques rápidos dentro de `3,0 s` (`3000 ms`) apagan el sistema de forma segura (`led-ctl --shutdown` + `/sbin/poweroff`).
- **Mapeo Dinámico IR 1-a-1 en Kodi y Modo Desarrollador (`/dev`):** desde el menú rápido/energía de Kodi o `http://<IP_DE_LA_BOX>:8080/dev`, elige cualquier función y pulsa 1 botón del mando (`ir-mouse-daemon` mediante `/dev/lirc0` guarda en `/etc/linuxbox/ir-overrides.json` en caliente protegiendo flechas, OK, Atrás y Borrar), con monitor IR en vivo y logs sanitizados.
- **Herramientas útiles:** `linuxbox board match`, `linuxbox board probe`, `linuxbox dev status|enable|export-remote`, `linuxbox ir capture`, `linuxbox ir test`, `linuxbox screen --mode kodi`.

---

## 5. Documentación Técnica Completa

- [`README.md`](../../../README.md) · [`CHANGELOG.md`](../../../CHANGELOG.md) — Resumen general, versiones y comandos `linuxbox`
- [`docs/ABOUT.md`](../../ABOUT.md) — Arquitectura híbrida, comunicación con hardware ARM y memoria
- [`CONTRIBUTING.md`](../../../CONTRIBUTING.md) · [`docs/ROADMAP.md`](../../ROADMAP.md) — Guía para contribuir y próximos pasos
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) · [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) · [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) · [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md)
