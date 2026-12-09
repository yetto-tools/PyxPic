"""Genera devices/<pic>/xc_inc.json: los nombres que define <xc.inc> de PIC-AS, tomados del Device Family Pack de Microchip (#93).

    python devices/xc_inc_from_dfp.py <carpeta del DFP, con xc8/ dentro> [nombre del DFP, p. ej. PIC10-12Fxxx_DFP]

El DFP es de Microchip Technology Inc. y se distribuye bajo la licencia Apache 2.0 (ver devices/NOTICE-xc_inc.md).
Los archivos generados no se editan a mano.
"""
import json
import pathlib
import re
import sys

# lo que el ensamblador ya define por su cuenta
BUILTIN = {"PAGEMASK", "BANKMASK", "SPACE_CODE", "SPACE_DATA", "SPACE_EEPROM"}


def parse(inc):
    symbols, macros = {}, {}
    for line in inc.read_text(encoding="utf-8", errors="replace").splitlines():
        equ = re.match(r"^([A-Za-z_]\w*)\s+equ\s+([0-9A-Fa-f]+)h\s*$", line)
        if equ:
            symbols[equ.group(1)] = int(equ.group(2), 16)
            continue
        define = re.match(r"^#define\s+([A-Za-z_]\w*)\s+(\S.*?)\s*$", line)
        if define:
            name, body = define.groups()
            if name != body and name not in BUILTIN and not name.endswith("_INC_"):
                macros[name] = body
    return symbols, macros


def main():
    dfp = pathlib.Path(sys.argv[1])
    version = dfp.name
    family = sys.argv[2] if len(sys.argv) > 2 else "PIC16Fxxx_DFP"  # p. ej. PIC10-12Fxxx_DFP
    here = pathlib.Path(__file__).parent
    for pack in sorted(p for p in here.iterdir() if p.is_dir()):
        inc = dfp / "xc8" / "pic" / "include" / "proc" / f"{pack.name}.inc"
        if not inc.exists():
            print(f"{pack.name}: el DFP no trae {inc.name}")
            continue
        symbols, macros = parse(inc)
        out = {
            "source": f"Microchip {family} {version}, xc8/pic/include/proc/{inc.name}; Copyright (c) Microchip Technology Inc.",
            "license": "Apache-2.0",
            "symbols": symbols,
            "macros": macros,
        }
        (pack / "xc_inc.json").write_text(json.dumps(out, indent=1, sort_keys=False) + "\n", encoding="utf-8", newline="\n")
        print(f"{pack.name}: {len(symbols)} simbolos, {len(macros)} macros")


if __name__ == "__main__":
    main()
