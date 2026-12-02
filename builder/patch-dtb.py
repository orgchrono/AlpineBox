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


def _find_gpio_leds_block(lines: list[str], blocks: list[dict]) -> dict | None:
    """Find the top-level/compatible gpio-leds device node without matching pinctrl pin groups."""
    for blk in blocks:
        depth = 0
        for idx in range(blk["start"] + 1, blk["end"]):
            clean = _strip_strings(lines[idx])
            if depth == 0 and re.match(r'^\s*compatible\s*=\s*"gpio-leds"\s*;', lines[idx]):
                return blk
            depth += clean.count("{") - clean.count("}")
    return next((b for b in blocks if b["path"] in ("/leds", "/gpio-leds")), None)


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
    gpio_leds_blk = _find_gpio_leds_block(lines, blocks)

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


def _find_node_phandle(lines: list[str], blk: dict | None) -> int | None:
    if blk is None:
        return None
    depth = 0
    for ln in lines[blk["start"] + 1 : blk["end"]]:
        clean = _strip_strings(ln)
        if depth == 0:
            m = re.match(r"^\s*(?:linux,)?phandle\s*=\s*<\s*([^>\s]+)\s*>\s*;", ln)
            if m:
                try:
                    return int(m.group(1), 0)
                except ValueError:
                    return None
        depth += clean.count("{") - clean.count("}")
    return None


def _ensure_direct_prop_in_block(
    lines: list[str],
    start: int,
    end: int,
    prop_name: str,
    prop_val_literal: str,
    indent: str,
) -> tuple[list[str], int, bool]:
    """Ensure a direct property on a DTS node without modifying child subnodes."""
    prop_re = re.compile(rf"^(\s*){re.escape(prop_name)}\s*=.*?;")
    depth = 0
    first_child_idx: int | None = None
    for idx in range(start + 1, end):
        clean = _strip_strings(lines[idx])
        if depth == 0:
            if "{" in clean and first_child_idx is None:
                first_child_idx = idx
            else:
                m = prop_re.match(lines[idx])
                if m:
                    desired = f"{m.group(1)}{prop_name} = {prop_val_literal};"
                    if lines[idx] != desired:
                        lines[idx] = desired
                        return lines, 0, True
                    return lines, 0, False
        depth += clean.count("{") - clean.count("}")

    insert_at = first_child_idx if first_child_idx is not None else end
    lines.insert(insert_at, f"{indent}{prop_name} = {prop_val_literal};")
    return lines, 1, True


def patch_uboot_fit_leds_dts(dts_text: str, plan: dict) -> tuple[str, dict]:
    """Silence EPHY/LEDs in U-Boot FIT fdt-1 so NET LED stays off during cold boot."""
    norm = dts_text.replace("\r\n", "\n")
    had_trailing_nl = norm.endswith("\n")
    lines = norm.splitlines()
    blocks = _index_blocks(lines)

    gpio_phandles = _resolve_gpio_phandles(lines, blocks)
    board_leds = (plan.get("board") or {}).get("leds") or []
    net_pins: set[tuple[int, int]] = set()
    expected_flags: dict[tuple[int, int], int] = {}
    for led in board_leds:
        role = str(led.get("role", "")).strip()
        window = str(led.get("window", "")).strip()
        chip = str(led.get("chip", "")).strip()
        line_num = int(led.get("line", 0))
        flag = 1 if led.get("active_low") else 0
        ph = gpio_phandles.get(chip)
        if ph is not None:
            expected_flags[(ph, line_num)] = flag
        if window == "net" or role.startswith("net"):
            m_chip = re.match(r"^gpiochip(\d+)$", chip)
            if m_chip:
                net_pins.add((int(m_chip.group(1), 10), line_num))

    pull_down_blk = next(
        (b for b in blocks if b["name"] == "pcfg-pull-down" or b["path"].endswith("/pcfg-pull-down")),
        None,
    )
    pull_down_phandle = _find_node_phandle(lines, pull_down_blk)

    phy_pins_blk = next(
        (b for b in blocks if b["name"] == "phy-pins" or b["path"].endswith("/phy-pins")),
        None,
    )
    phy_pins_phandle = _find_node_phandle(lines, phy_pins_blk)

    phy_pins_patched = 0
    if phy_pins_blk is not None and net_pins:
        block_body = "\n".join(lines[phy_pins_blk["start"] + 1 : phy_pins_blk["end"]])
        m_pins = re.search(r"^(\s*)rockchip,pins\s*=\s*<([^>]+)>\s*;", block_body, re.MULTILINE | re.DOTALL)
        if m_pins:
            raw_toks = m_pins.group(2).strip().split()
            try:
                nums = [int(t, 0) for t in raw_toks]
            except ValueError:
                nums = []
            if nums and len(nums) % 4 == 0:
                changed_tuples = 0
                for idx in range(0, len(nums), 4):
                    bank, pin, mux, cfg = nums[idx : idx + 4]
                    if (bank, pin) in net_pins:
                        new_cfg = pull_down_phandle if pull_down_phandle is not None else cfg
                        if mux != 0 or cfg != new_cfg:
                            nums[idx + 2] = 0
                            nums[idx + 3] = new_cfg
                            changed_tuples += 1
                if changed_tuples > 0:
                    phy_pins_patched = changed_tuples
                    formatted = " ".join(f"0x{n:02x}" for n in nums)
                    new_body = (
                        block_body[: m_pins.start()]
                        + f"{m_pins.group(1)}rockchip,pins = <{formatted}>;"
                        + block_body[m_pins.end() :]
                    )
                    lines[phy_pins_blk["start"] + 1 : phy_pins_blk["end"]] = new_body.splitlines()
                    blocks = _index_blocks(lines)

    if phy_pins_phandle is not None:
        pinctrl_blk = next(
            (b for b in blocks if b["path"] == "/pinctrl" or b["name"] == "pinctrl"),
            None,
        )
        if pinctrl_blk is not None:
            depth = 0
            for idx in range(pinctrl_blk["start"] + 1, pinctrl_blk["end"]):
                clean = _strip_strings(lines[idx])
                if depth == 0:
                    mp0 = re.match(r"^(\s*)pinctrl-0\s*=\s*<([^>]+)>\s*;", lines[idx])
                    if mp0:
                        try:
                            cells = [int(t, 0) for t in mp0.group(2).strip().split()]
                        except ValueError:
                            cells = []
                        if cells and phy_pins_phandle not in cells:
                            cells.append(phy_pins_phandle)
                            formatted_cells = " ".join(f"0x{c:02x}" for c in cells)
                            lines[idx] = f"{mp0.group(1)}pinctrl-0 = <{formatted_cells}>;"
                        break
                depth += clean.count("{") - clean.count("}")

    ethernet_disabled = 0
    eth_blk = next(
        (b for b in blocks if b["name"] == "ethernet@30200000" or b["name"].startswith("ethernet@")),
        None,
    )
    if eth_blk is None:
        for blk in blocks:
            depth = 0
            for ln in lines[blk["start"] + 1 : blk["end"]]:
                clean = _strip_strings(ln)
                if depth == 0 and re.search(r'^\s*compatible\s*=\s*".*?(?:gmac|dwmac)', ln):
                    eth_blk = blk
                    break
                depth += clean.count("{") - clean.count("}")
            if eth_blk is not None:
                break
    if eth_blk is not None:
        eth_indent = (eth_blk["indent"] or "\t") + "\t"
        lines, _, eth_changed = _ensure_direct_prop_in_block(
            lines, eth_blk["start"], eth_blk["end"], "status", '"disabled"', eth_indent
        )
        if eth_changed:
            ethernet_disabled += 1
            blocks = _index_blocks(lines)

    leds_blk = _find_gpio_leds_block(lines, blocks)

    if leds_blk is None and blocks:
        root_blk = next((b for b in blocks if b["path"] == "/"), blocks[0])
        root_end = root_blk["end"]
        lines[root_end:root_end] = [
            "",
            "\tleds {",
            '\t\tcompatible = "gpio-leds";',
            "\t};",
        ]
        blocks = _index_blocks(lines)
        leds_blk = next((b for b in blocks if b["path"] == "/leds"), None)

    existing_leds_silenced = 0
    leds_injected = 0
    existing_pins: set[tuple[int, int]] = set()
    existing_names: set[str] = set()

    if leds_blk is not None:
        gl_depth = leds_blk["depth"]
        child_paths = [
            b["path"]
            for b in blocks
            if b["start"] > leds_blk["start"]
            and b["end"] < leds_blk["end"]
            and b["depth"] == gl_depth + 1
        ]
        for cpath in reversed(child_paths):
            blocks = _index_blocks(lines)
            cblk = next((b for b in blocks if b["path"] == cpath), None)
            if cblk is None:
                continue
            existing_names.add(cblk["name"])
            child_indent = (cblk["indent"] or "\t\t") + "\t"
            for idx in range(cblk["start"] + 1, cblk["end"]):
                m_prop = re.match(r"^(\s*)[A-Za-z0-9_,.-]+\s*=", lines[idx])
                if m_prop:
                    child_indent = m_prop.group(1)
                    break
            changed_gpio_pol = False
            for idx in range(cblk["start"] + 1, cblk["end"]):
                mg = re.match(r"^(\s*)gpios\s*=\s*<([^>]+)>\s*;", lines[idx])
                if mg:
                    toks = mg.group(2).strip().split()
                    if len(toks) >= 2:
                        try:
                            g_ph = int(toks[0], 0)
                            g_line = int(toks[1], 0)
                            existing_pins.add((g_ph, g_line))
                            if len(toks) >= 3 and (g_ph, g_line) in expected_flags:
                                want_flag = expected_flags[(g_ph, g_line)]
                                cur_flag = int(toks[2], 0)
                                if cur_flag != want_flag:
                                    lines[idx] = f"{mg.group(1)}gpios = <0x{g_ph:02x} 0x{g_line:02x} 0x{want_flag:02x}>;"
                                    changed_gpio_pol = True
                        except ValueError:
                            pass
            lines, _, ch_state = _ensure_direct_prop_in_block(
                lines, cblk["start"], cblk["end"], "default-state", '"off"', child_indent
            )
            if changed_gpio_pol or ch_state:
                existing_leds_silenced += 1

        blocks = _index_blocks(lines)
        leds_blk = next((b for b in blocks if b["path"] == leds_blk["path"]), leds_blk)
        parent_indent = leds_blk["indent"] or "\t"
        node_indent = parent_indent + "\t"
        prop_indent = node_indent + "\t"

        if phy_pins_phandle is not None:
            lines, delta1, _ = _ensure_direct_prop_in_block(
                lines, leds_blk["start"], leds_blk["end"], "pinctrl-names", '"default"', node_indent
            )
            lines, _, _ = _ensure_direct_prop_in_block(
                lines,
                leds_blk["start"],
                leds_blk["end"] + delta1,
                "pinctrl-0",
                f"<0x{phy_pins_phandle:02x}>",
                node_indent,
            )
            blocks = _index_blocks(lines)
            leds_blk = next((b for b in blocks if b["path"] == leds_blk["path"]), leds_blk)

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
                    f"{node_indent}}};",
                ]
            )
            existing_pins.add((ph, line_num))
            existing_names.add(role_name)
            leds_injected += 1

        if insert_lines:
            end_idx = leds_blk["end"]
            lines[end_idx:end_idx] = insert_lines

    out = "\n".join(lines) + ("\n" if had_trailing_nl or lines else "")
    stats = {
        "phy_pins_patched": phy_pins_patched,
        "ethernet_disabled": ethernet_disabled,
        "existing_leds_silenced": existing_leds_silenced,
        "leds_injected": leds_injected,
        "gpio_phandles": gpio_phandles,
    }
    return out, stats


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Apply SSOT patches to RK322x Linux or U-Boot FIT DTS/DTB")
    parser.add_argument("--plan", type=Path, required=True, help="Path to build-plan.json")
    parser.add_argument("--in", dest="dts_in", type=Path, help="Input .dts file")
    parser.add_argument("--out", dest="dts_out", type=Path, help="Output .dts file")
    parser.add_argument("--dtb-in", type=Path, help="Input .dtb file (requires dtc)")
    parser.add_argument("--dtb-out", type=Path, help="Output .dtb file (requires dtc)")
    parser.add_argument(
        "--uboot-fdt",
        action="store_true",
        help="Patch U-Boot FIT fdt-1 (pull-down phy-pins + disable GMAC in U-Boot + default-state=off)",
    )
    args = parser.parse_args(argv)

    plan = json.loads(args.plan.read_text(encoding="utf-8"))
    patch_fn = patch_uboot_fit_leds_dts if args.uboot_fdt else patch_dts_text

    if args.dts_in and args.dts_out:
        src = args.dts_in.read_text(encoding="utf-8", errors="replace")
        patched, stats = patch_fn(src, plan)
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
            patched, stats = patch_fn(raw_dts.read_text(encoding="utf-8", errors="replace"), plan)
            patched_dts.write_text(patched, encoding="utf-8", newline="\n")
            subprocess.run(
                ["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", str(args.dtb_out), str(patched_dts)],
                check=True,
            )
        print(f"OK: DTB patched -> {args.dtb_out} ({stats})")
        return 0

    parser.error("Provide (--in and --out) or (--dtb-in and --dtb-out)")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
