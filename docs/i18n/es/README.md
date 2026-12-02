# AlpineBox — Guía del Usuario (Español)

> Idioma: [English](../../../README.md) · [Português (Brasil)](../pt-BR/README.md) · **Español**

**AlpineBox** convierte TV Boxes Rockchip RK322x (validado en **BTV E9 / R29 `XT-MX5_V01`** y estructurado mediante SSOT para **A95X R1**, **MXQ 4K** y **RK3229 XMS6**) en un sistema **Dual-Mode grabado directamente en la eMMC interna** (sin tarjeta microSD tras la instalación):

- **AlpineBox Desktop (`E16 + Web Hub :8080`)**: escritorio ligero no-root con navegador, portal web local en el puerto `8080`, control remoto IR (ratón y botón Power multi-toque) y controlador LED PWM calibrado ópticamente.
- **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)**: centro multimedia a pantalla completa con decodificación por hardware (`rkvdec` / `hantro` / `rockchip-rga`) + respaldo automático en CPU quad-core sin congelamientos, GPU Mali-400 hasta `500 MHz` (`simple_ondemand` `50 ms`), caché de lectura anticipada de `40 MiB`, detección EDID (`1080p60` nativo en Smart TVs / `720p60` automático en capturadoras Blackmagic `BMD HDMI` en OBS), audio HDMI ALSA `48 kHz` limpio y compatibilidad con **Disney+**, **Netflix**, **Prime Video**, **HBO Max**, **Paramount+** y **YouTube**.

---

## 1. Grabación Directa en eMMC (Sin Tarjeta SD)

```sh
# 1. Genere y valide su configuracion local (btv.toml)
cargo run --release -p btv-cli -- init
cargo run --release -p btv-cli -- validate

# 2. Compruebe las fuentes y compile la imagen comprimida Dual-Mode
cargo run --release -p btv-cli -- sources check
cargo run --release -p btv-cli -- build --target fusion --compress

# 3. Grabe directamente en la eMMC por USB Maskrom (puerto OTG)
cargo run --release -p btv-cli -- flash
```

En Windows, `btv flash` integra el flujo mediante **WSL2 (`usbipd-win`)** o **RKDevTool** (`VID 2207 / PID 320b`). Consulta todos los detalles en [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Máximo Rendimiento (`1080p60` en TV, `720p60` en OBS)

- **Smart TVs Full HD (`1080p60`)**: `btv-linuxtv-init` inspecciona el EDID del conector DRM y selecciona `1920x1080 @ 60 Hz` automáticamente.
- **Capturadoras HDMI antiguas (Blackmagic `BMD HDMI`)**: al detectar un reloj de píxel DTD máximo de `<= 75000 kHz`, la caja ajusta automáticamente `1280x720 @ 60 Hz` con audio PCM `48 kHz` para evitar pantalla negra en OBS (pudiendo fijarse `1080p30` o `1080p60` mediante `BTV_HDMI_MODE`).
- **Reproducción fluida sin cortes**: gobernador CPU `schedutil` (con fallback `ondemand`), GPU Mali-400 en `simple_ondemand` con sondeo rápido de `50 ms`, prioridad `ionice`/`nice`, `cma=128M` y buffer de streaming de `40 MiB` (`readfactor 6.0`, bloques de `128 KB`).

---

## 3. Cambio Rápido de Modo y Sesiones de Streaming

- **Cambiar entre Escritorio y LinuxTV (~3 s):** desde el icono **LinuxTV**, el **Web Hub** (`http://box.local:8080`) o por SSH (`sudo btv-mode-switch linuxtv` / `sudo btv-mode-switch desktop`).
- **Sesiones preservadas:** el despliegue OTA (`btv deploy --host <IP> --skip-packages`) mantiene intactas tus sesiones de **Disney+** y **Netflix**.
- **Interfaz multi-idioma, miniaturas y Kodi Account Hub en 3 Rieles (`skin.alpinebox` rev 9):** traducción completa en **Español**, **English** y **Português (Brasil)** vía SSOT `[desktop].locale` (`es_ES.UTF-8`, `en_US.UTF-8`, `pt_BR.UTF-8`), tarjetas sin recortes en Wall `500`, código QR automático offline en diálogos de activación (`google.com/device`, `key.requirement`, Disney+, Max, etc.) y Gestor de Cuentas en TV y `http://box.local:8080/accounts` con asistente Google/YouTube API v3 (`client_secret_*.json`), **YouTube Libre (Sin API)**, importación de correo ya conectado y subida de `NFAuthenticationKey.key` (Netflix).

---

## 4. LEDs Frontales, Botón Power e IR Remoto

- **Semántica (`[leds]` `standard`):** `POWER` verde en Escritorio, **lima** en LinuxTV, naranja en alerta térmica (`>= 88 °C`), rojo suave en standby y rojo intenso al apagar; `NET` muestra Ethernet (verde), Wi-Fi (lima), enlace sin IP (naranja) o desconectado (rojo).
- **Botón Power IR:** 1 toque alterna **Standby ↔ Activo**; 3 toques rápidos dentro de `2,5 s` apagan la caja de forma segura.
- **Captura de botones IR adicionales:**
  ```sh
  sudo python3 /usr/local/bin/btv-ir-mouse-daemon --capture
  ```
- **Silenciar el LED verde fuerte de `NET` al encender (U-Boot FIT):** consulta el procedimiento con respaldo obligatorio de los primeros 4 MiB de `/dev/mmcblk2` en [**Hardware BTV E9 (EN)**](../../hardware-btv-e9.md).

---

## 5. Documentación Técnica Completa (Inglés — SSOT)

- [`README.md`](../../../README.md) — Resumen general y comandos `btv`
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) — Esquemas SSOT (`boards/`, `profiles/`, `sources.toml`)
- [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) — VPU, Mali-400, EDID/OBS, audio 48 kHz e i18n
- [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) — GPIOs protegidos, LEDs Tri-State PWM y parche U-Boot FIT
- [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md) — Grabación eMMC Maskrom y despliegue OTA
