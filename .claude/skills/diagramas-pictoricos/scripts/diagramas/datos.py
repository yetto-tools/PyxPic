"""Carga y validacion de los datos de chips y placas (skills/diagramas-pictoricos/datos/*.json)."""
import glob
import json
import os

DIR = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "datos"))
TIPOS_PIN = {"gpio", "power", "gnd", "reset", "especial", "flash", "nc"}


def catalogo():
    """Los id disponibles (nombre de archivo sin .json)."""
    return sorted(os.path.splitext(os.path.basename(f))[0] for f in glob.glob(os.path.join(DIR, "*.json")))


def cargar(id_):
    ruta = os.path.join(DIR, id_ + ".json")
    if not os.path.isfile(ruta):
        raise KeyError(f"no hay datos para '{id_}'. Disponibles: {', '.join(catalogo())}")
    with open(ruta, encoding="utf-8") as f:
        return json.load(f)


def posicion(d, pin):
    """(lado, fila) de un pin: «izq»/«der» y fila contada desde arriba. En un DIP: izquierda baja del pin 1 y derecha sube hasta el pin N."""
    if d["tipo"] == "modulo":
        if d.get("dibujo", {}).get("giro180"):
            # la placa se dibuja girada 180 grados (USB arriba, como en las fotos): izquierda <-> derecha y las filas se invierten
            filas = max(p["fila"] for p in d["pines"]) + 1
            return ("der" if pin["lado"] == "izq" else "izq"), filas - 1 - pin["fila"]
        return pin["lado"], pin["fila"]
    n_total = len(d["pines"])
    mitad = n_total // 2
    n = pin["n"]
    return ("izq", n - 1) if n <= mitad else ("der", n_total - n)


def pin(d, n_o_nombre):
    """El pin por numero o por nombre (el primero que coincida)."""
    for p in d["pines"]:
        if p["n"] == n_o_nombre or p["nombre"] == n_o_nombre:
            return p
    raise KeyError(f"{d['nombre']} no tiene el pin '{n_o_nombre}'")


def validar(d):
    """Lista de problemas (vacia = datos coherentes)."""
    e = []
    for campo in ("id", "nombre", "familia", "tipo", "pines", "fuentes", "verificado"):
        if campo not in d:
            e.append(f"falta '{campo}'")
    if e:
        return e
    ns = [p["n"] for p in d["pines"]]
    if sorted(ns) != list(range(1, len(ns) + 1)):
        e.append("los numeros de pin no son 1..N sin repetir")
    for p in d["pines"]:
        if p.get("tipo") not in TIPOS_PIN:
            e.append(f"pin {p['n']}: tipo desconocido '{p.get('tipo')}'")
    if d["tipo"] == "dip" and len(ns) % 2:
        e.append("un DIP tiene un numero par de pines")
    if d["tipo"] == "modulo":
        for lado in ("izq", "der"):
            filas = sorted(p["fila"] for p in d["pines"] if p.get("lado") == lado)
            # las filas pueden tener huecos (las cabeceras del UNO se separan en grupos), pero no repetirse ni ser negativas
            if len(set(filas)) != len(filas) or any(f < 0 for f in filas):
                e.append(f"lado {lado}: filas repetidas o negativas")
        if any(p.get("lado") not in ("izq", "der") for p in d["pines"]):
            e.append("hay pines de un modulo sin lado")
        if "dibujo" not in d or "estilo" not in d["dibujo"]:
            e.append("un modulo necesita dibujo.estilo")
    if not d["fuentes"]:
        e.append("sin fuentes")
    return e
