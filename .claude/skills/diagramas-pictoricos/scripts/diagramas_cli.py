#!/usr/bin/env python3
"""Linea de comandos de diagramas-pictoricos.

    python diagramas_cli.py listar                       los chips y placas con datos
    python diagramas_cli.py validar                      comprueba la coherencia de todos los datos
    python diagramas_cli.py pinout <id|todos> [-o DIR]   pinout completo en SVG
    python diagramas_cli.py ejemplo <nombre|todos> [-o DIR]  diagramas de montaje de ejemplo
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from diagramas import datos  # noqa: E402


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("listar")
    sub.add_parser("validar")
    for nombre in ("pinout", "ejemplo"):
        p = sub.add_parser(nombre)
        p.add_argument("que")
        p.add_argument("-o", "--salida", default="salida")
    a = ap.parse_args(argv)
    if a.cmd == "listar":
        for i in datos.catalogo():
            d = datos.cargar(i)
            print(f"{i:22} {d['familia']:8} {d['tipo']:6} {len(d['pines']):3} pines  {d['nombre']}")
        return 0
    if a.cmd == "validar":
        mal = 0
        for i in datos.catalogo():
            for e in datos.validar(datos.cargar(i)):
                print(f"{i}: {e}")
                mal += 1
        print("datos coherentes" if not mal else f"{mal} problemas")
        return 1 if mal else 0
    if a.cmd == "pinout":
        from diagramas import pinout
        for i in (datos.catalogo() if a.que == "todos" else [a.que]):
            print(pinout.pinout(datos.cargar(i), a.salida))
        return 0
    if a.cmd == "ejemplo":
        from diagramas import ejemplos
        for r in ejemplos.generar(a.que, a.salida):
            print(r)
        return 0


if __name__ == "__main__":
    sys.exit(main())
