#!/usr/bin/env python3
"""Aplica patches SSOT no DTS/DTB RK322x (habilita HDMI/GPU/IR/MMC/SARADC e silencia LEDs no boot)."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ENABLE_NODE_TARGETS = (
    "dwmmc@30020000",
    "mmc@30020000",
    "hdmi@200a0000",
    "hdmi-phy@12030000",
    "phy@12030000",
    "vop@20050000",
    "gpu@20000000",
    "ir@110b0000",
    "ir-receiver",
    "saradc@11060000",
    "adc@11060000",
    "display-subsystem",
    "gpio-leds",
)

FALLBACK_GPIO_NODES = {
    "gpiochip0": "gpio@11110000",
    "gpiochip1": "gpio@11120000",
    "gpiochip2": "gpio@11130000",
    "gpiochip3": "gpio@11140000",
}


def _strip_strings(text: str) -> str:
    return re.sub(r'"[^"\\]*(?:\\.[^"\\]*)*"', '""', text)


def _index_blocks(lines: list[str]) -> list[dict]:
    """Indexa blocos DTS por caminho completo e profundidade de chaves."""
    stack: list[dict] = []
    blocks: list[dict] = []
    for idx, line in enumerate(lines):
        clean = _strip_strings(line)
        clean = re.sub(r"//.*$", "", clean)
        stripped = clean.strip()

        opens = clean.count("{")
        closes = clean.count("}")

        for _ in range(opens):
            m = re.match(r"^(?:[A-Za-z0-9_.,+\-@:]+\s*:\s*)?([A-Za-z0-9_.,+\-@/]+)\s*\{", stripped)
            name = m.group(1) if m else ""
            parent_path = stack[-1]["path"] if stack else ""
            if name == "/":
                full_path = "/"
            elif not parent_path or parent_path == "/":
                full_path = f"/{name}" if name else "/"
            else:
                full_path = f"{parent_path}/{name}"
            indent_m = re.match(r"^(\s*)", line)
            blk = {
                "name": name,
                "path": full_path,
                "start": idx,
                "end": idx,
                "depth": len(stack),
                "indent": indent_m.group(1) if indent_m else "",
            }
            stack.append(blk)
            blocks.append(blk)

        for _ in range(closes):
            if stack:
                finished = stack.pop()
                finished["end"] = idx

    return blocks


def _resolve_gpio_phandles(lines: list[str], blocks: list[dict]) -> dict[str, int]:
    """Resolve phandles de gpiochip0..3 a partir de /aliases ou enderecos RK322x."""
    alias_paths: dict[str, str] = {}
    for blk in blocks:
        if blk["path"] == "/aliases":
            for ln in lines[blk["start"] + 1 : blk["end"]]:
                m = re.match(r'^\s*gpio([0-3])\s*=\s*"([^"]+)"\s*;', ln)
                if m:
                    alias_paths[f"gpiochip{m.group(1)}"] = m.group(2).strip()
            break

    phandles: dict[str, int] = {}
    for chip, fallback_name in FALLBACK_GPIO_NODES.items():
        wanted_path = alias_paths.get(chip, "")
        target_blk = None
        if wanted_path:
            for blk in blocks:
                if blk["path"] == wanted_path:
                    target_blk = blk
                    break
        if target_blk is None:
            for blk in blocks:
                if blk["name"] == fallback_name or blk["path"].endswith(f"/{fallback_name}"):
                    target_blk = blk
                    break
        if target_blk is None:
            continue

        for ln in lines[target_blk["start"] + 1 : target_blk["end"]]:
            m = re.match(r"^\s*(?:linux,)?phandle\s*=\s*<\s*([^>\s]+)\s*>\s*;", ln)
            if m:
                try:
                    phandles[chip] = int(m.group(1), 0)
                    break
                except ValueError:
                    pass
    return phandles


def _matches_enable_target(node_name: str) -> bool:
    for target in ENABLE_NODE_TARGETS:
        if node_name == target or node_name.endswith(target):
            return True
    return False


def _ensure_prop_in_block(lines: list[str], start: int, end: int, prop_name: str, prop_val_literal: str, indent: str) -> tuple[list[str], int, bool]:
    """Garante propriedade dentro de um bloco folha DTS sem duplicar."""
    prop_re = re.compile(rf"^(\s*){re.escape(prop_name)}\s*=.*?;")
    for idx in range(start + 1, end):
        m = prop_re.match(lines[idx])
        if m:
            desired = f"{m.group(1)}{prop_name} = {prop_val_literal};"
            if lines[idx] != desired:
                lines[idx] = desired
                return lines, 0, True
            return lines, 0, False

    insert_line = f"{indent}{prop_name} = {prop_val_literal};"
    lines.insert(end, insert_line)
    return lines, 1, True


def patch_dts_text(dts_text: str, plan: dict) -> tuple[str, dict]:
    """Aplica patches determinísticos de perifericos e LEDs silenciosos no DTS RK322x."""
    norm = dts_text.replace("\r\n", "\n")
    had_trailing_nl = norm.endswith("\n")
    lines = norm.splitlines()
    blocks = _index_blocks(lines)

    # 1. Habilitar perifericos criticos (status = "disabled" -> "okay") no escopo direto
    nodes_enabled = 0
    for blk in blocks:
        if not _matches_enable_target(blk["name"]):
            continue
        depth = 0
        for idx in range(blk["start"] + 1, blk["end"]):
            clean = _strip_strings(lines[idx])
            if depth == 0 and re.match(r'^\s*status\s*=\s*"disabled"\s*;', lines[idx]):
                lines[idx] = re.sub(r'"disabled"', '"okay"', lines[idx], count=1)
                nodes_enabled += 1
            depth += clean.count("{") - clean.count("}")

    gpio_phandles = _resolve_gpio_phandles(lines, blocks)

    # 2. Localizar bloco gpio-leds (injeta no root "/" se nao existir)
    gpio_leds_blk = next(
        (b for b in blocks if b["name"] == "gpio-leds" or b["path"] == "/gpio-leds"),
        None,
    )
    if gpio_leds_blk is None:
        for blk in blocks:
            depth = 0
            for idx in range(blk["start"] + 1, blk["end"]):
                clean = _strip_strings(lines[idx])
                if depth == 0 and re.match(r'^\s*compatible\s*=\s*"gpio-leds"\s*;', lines[idx]):
                    gpio_leds_blk = blk
                    break
                depth += clean.count("{") - clean.count("}")
            if gpio_leds_blk is not None:
                break

    if gpio_leds_blk is None and blocks:
        root_blk = next((b for b in blocks if b["path"] == "/"), blocks[0])
        root_end = root_blk["end"]
        lines[root_end:root_end] = [
            "",
            "\tgpio-leds {",
            '\t\tcompatible = "gpio-leds";',
            "\t};",
        ]
        blocks = _index_blocks(lines)
        gpio_leds_blk = next((b for b in blocks if b["path"] == "/gpio-leds"), None)

    existing_leds_silenced = 0
    leds_injected = 0
    existing_pins: set[tuple[int, int]] = set()
    existing_names: set[str] = set()

    if gpio_leds_blk is not None:
        # Processa filhos existentes do gpio-leds do fim para o inicio para manter indices
        gl_depth = gpio_leds_blk["depth"]
        child_paths = [
            b["path"]
            for b in blocks
            if b["start"] > gpio_leds_blk["start"]
            and b["end"] < gpio_leds_blk["end"]
            and b["depth"] == gl_depth + 1
        ]
        for cpath in reversed(child_paths):
            blocks = _index_blocks(lines)
            cblk = next((b for b in blocks if b["path"] == cpath), None)
            if cblk is None:
                continue
            existing_names.add(cblk["name"])
            child_indent = cblk["indent"] + "\t"
            for idx in range(cblk["start"] + 1, cblk["end"]):
                m_prop = re.match(r"^(\s*)[A-Za-z0-9_,.-]+\s*=", lines[idx])
                if m_prop:
                    child_indent = m_prop.group(1)
                    break
            for idx in range(cblk["start"] + 1, cblk["end"]):
                mg = re.match(r"^\s*gpios\s*=\s*<([^>]+)>\s*;", lines[idx])
                if mg:
                    toks = mg.group(1).strip().split()
                    if len(toks) >= 2:
                        try:
                            existing_pins.add((int(toks[0], 0), int(toks[1], 0)))
                        except ValueError:
                            pass
            changed_any = False
            lines, delta1, ch1 = _ensure_prop_in_block(lines, cblk["start"], cblk["end"], "default-state", '"off"', child_indent)
            changed_any = changed_any or ch1
            lines, _, ch2 = _ensure_prop_in_block(lines, cblk["start"], cblk["end"] + delta1, "linux,default-trigger", '"none"', child_indent)
            changed_any = changed_any or ch2
            if changed_any:
                existing_leds_silenced += 1

        # Reindexa gpio-leds apos possiveis insercoes em filhos existentes
        blocks = _index_blocks(lines)
        gpio_leds_blk = next(
            (b for b in blocks if b["path"] == gpio_leds_blk["path"]),
            gpio_leds_blk,
        )
        parent_indent = gpio_leds_blk["indent"] or "\t"
        node_indent = parent_indent + "\t"
        prop_indent = node_indent + "\t"

        board_leds = (plan.get("board") or {}).get("leds") or []
        insert_lines: list[str] = []
        for led in board_leds:
            chip = str(led.get("chip", "")).strip()
            ph = gpio_phandles.get(chip)
            if ph is None:
                continue
            line_num = int(led.get("line", 0))
            if (ph, line_num) in existing_pins:
                continue
            role_name = str(led.get("role", "led")).strip().replace("_", "-")
            if role_name in existing_names:
                continue
            flag = 1 if led.get("active_low") else 0
            label = str(led.get("label") or role_name).replace('"', "'")
            insert_lines.extend(
                [
                    "",
                    f"{node_indent}{role_name} {{",
                    f"{prop_indent}gpios = <0x{ph:02x} 0x{line_num:02x} 0x{flag:02x}>;",
                    f'{prop_indent}label = "{label}";',
                    f'{prop_indent}default-state = "off";',
                    f'{prop_indent}linux,default-trigger = "none";',
                    f"{node_indent}}};",
                ]
            )
            existing_pins.add((ph, line_num))
            existing_names.add(role_name)
            leds_injected += 1

        if insert_lines:
            end_idx = gpio_leds_blk["end"]
            lines[end_idx:end_idx] = insert_lines

    out = "\n".join(lines) + ("\n" if had_trailing_nl or lines else "")
    stats = {
        "nodes_enabled": nodes_enabled,
        "existing_leds_silenced": existing_leds_silenced,
        "leds_injected": leds_injected,
        "gpio_phandles": gpio_phandles,
    }
    return out, stats


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Aplica patch SSOT em DTS/DTB RK322x")
    parser.add_argument("--plan", type=Path, required=True, help="Caminho para build-plan.json")
    parser.add_argument("--in", dest="dts_in", type=Path, help="Arquivo .dts de entrada")
    parser.add_argument("--out", dest="dts_out", type=Path, help="Arquivo .dts de saida")
    parser.add_argument("--dtb-in", type=Path, help="Arquivo .dtb de entrada (requer dtc)")
    parser.add_argument("--dtb-out", type=Path, help="Arquivo .dtb de saida (requer dtc)")
    args = parser.parse_args(argv)

    plan = json.loads(args.plan.read_text(encoding="utf-8"))

    if args.dts_in and args.dts_out:
        src = args.dts_in.read_text(encoding="utf-8", errors="replace")
        patched, stats = patch_dts_text(src, plan)
        args.dts_out.write_text(patched, encoding="utf-8", newline="\n")
        print(f"OK: DTS patched ({stats})")
        return 0

    if args.dtb_in and args.dtb_out:
        with tempfile.TemporaryDirectory(prefix="btv_dtb_patch_") as tmpd:
            tmp_dir = Path(tmpd)
            raw_dts = tmp_dir / "in.dts"
            patched_dts = tmp_dir / "out.dts"
            subprocess.run(
                ["dtc", "-q", "-I", "dtb", "-O", "dts", "-o", str(raw_dts), str(args.dtb_in)],
                check=True,
            )
            patched, stats = patch_dts_text(raw_dts.read_text(encoding="utf-8", errors="replace"), plan)
            patched_dts.write_text(patched, encoding="utf-8", newline="\n")
            subprocess.run(
                ["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", str(args.dtb_out), str(patched_dts)],
                check=True,
            )
        print(f"OK: DTB patched -> {args.dtb_out} ({stats})")
        return 0

    parser.error("Informe (--in e --out) ou (--dtb-in e --dtb-out)")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
