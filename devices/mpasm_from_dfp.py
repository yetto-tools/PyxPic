"""Genera devices/<pic>/mpasm.json: los nombres de configuracion de MPASM (`_WDT_OFF`, `_INTRC_OSC_NOCLKOUT`...) y a que ajuste de PIC-AS equivalen (#56).

    python devices/mpasm_from_dfp.py <carpeta del DFP, con xc8/ dentro> [nombre del DFP, p. ej. PIC10-12Fxxx_DFP]

Sale del archivo EDC del dispositivo (edc/<PIC>.PIC) del Device Family Pack de Microchip, que se distribuye bajo la licencia Apache 2.0
(ver devices/NOTICE-xc_inc.md). Para cada valor de cada ajuste se anotan los alias heredados (`LegacyAlias`) y el nombre que MPASM deriva
por regla (`_<AJUSTE>_<VALOR>`). Los archivos generados no se editan a mano.
"""
import json
import pathlib
import sys
import xml.etree.ElementTree as ET

NS = {"edc": "http://crownking/edc"}


def local(tag):
    return tag.rsplit("}", 1)[-1]


def attr(el, nombre):
    for k, v in el.attrib.items():
        if k.rsplit("}", 1)[-1] == nombre:
            return v
    return None


def leer(edc):
    """{nombre MPASM: {"word": CONFIGn, "setting": AJUSTE, "value": VALOR}} y el orden de las palabras."""
    arbol = ET.parse(edc)
    alias = {}
    for dcr in arbol.iter():
        if local(dcr.tag) != "DCRDef":
            continue
        palabra = attr(dcr, "cname")
        for campo in dcr.iter():
            if local(campo.tag) != "DCRFieldDef":
                continue
            ajuste = attr(campo, "cname")
            if not ajuste:
                continue
            for sem in campo.iter():
                if local(sem.tag) != "DCRFieldSemantic":
                    continue
                valor = attr(sem, "cname")
                if not valor:
                    continue
                entrada = {"word": palabra, "setting": ajuste, "value": valor}
                alias.setdefault(f"_{ajuste}_{valor}", entrada)          # el nombre que MPASM deriva por regla
                for hijo in sem.iter():
                    if local(hijo.tag) == "LegacyAlias" and attr(hijo, "cname"):
                        alias[attr(hijo, "cname")] = entrada
    return alias


def main():
    dfp = pathlib.Path(sys.argv[1])
    version = dfp.name
    family = sys.argv[2] if len(sys.argv) > 2 else "PIC16Fxxx_DFP"  # p. ej. PIC10-12Fxxx_DFP
    aqui = pathlib.Path(__file__).parent
    for pack in sorted(p for p in aqui.iterdir() if p.is_dir()):
        edc = dfp / "edc" / f"{pack.name.upper()}.PIC"
        if not edc.exists():
            print(f"{pack.name}: el DFP no trae {edc.name}")
            continue
        alias = leer(edc)
        salida = {
            "source": f"Microchip {family} {version}, edc/{edc.name} (LegacyAlias y nombres derivados); Copyright (c) Microchip Technology Inc.",
            "license": "Apache-2.0",
            "config": dict(sorted(alias.items())),
        }
        (pack / "mpasm.json").write_text(json.dumps(salida, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
        print(f"{pack.name}: {len(alias)} nombres de configuracion")


if __name__ == "__main__":
    main()
