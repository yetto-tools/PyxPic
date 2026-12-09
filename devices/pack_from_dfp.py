"""Genera un Device Pack (devices/<pic>/) a partir de un Device Family Pack de Microchip (`.atpack`).

    python devices/pack_from_dfp.py <atpack | carpeta con .atpack | carpeta del DFP> --list
    python devices/pack_from_dfp.py <atpack | carpeta ...> PIC12F675 [PIC16F630 ...] [--out devices] [--force]

Lee el archivo EDC del chip (edc/<PIC>.PIC, licencia Apache 2.0 del DFP; ver devices/NOTICE-xc_inc.md) y escribe device.json, memory.json,
pins.json, config.json, registers.json y peripherals.json. Despues se comprueba con `pyxpic device validate devices/<pic>`.

Lo que sale directo del EDC: memoria de programa y de datos, EEPROM, pila, todos los registros con sus bits, las palabras de configuracion con sus
valores y los pines con sus funciones. Lo que NO trae el EDC y se infiere o se deja marcado:
  - peripherals.json se deduce de los registros y de los nombres de las funciones de pin (TIMER1 si hay T1CON, ADC si hay ADCON0, ...).
  - el EDC no trae paginas del datasheet: toda `page` vale 1 y las fuentes dicen «EDC del DFP».
  - frecuencia maxima, tension de alimentacion y limites electricos no estan en el EDC: se usan los tipicos de la gama y se avisa en `sources`.
  - un solo encapsulado (el que lista el EDC), sin pull-ups ni interrupcion por cambio por pin.
El pack sale con `support_level: experimental`. Solo se admite la gama media clasica (14 bits, arquitectura `16xxxx`); el resto se rechaza.
Los archivos generados no se editan a mano: se vuelve a correr la herramienta.
"""
import argparse
import json
import os
import pathlib
import re
import sys
import xml.etree.ElementTree as ET
import zipfile


def local(tag):
    return tag.rsplit("}", 1)[-1]


def attr(el, nombre, default=None):
    for k, v in el.attrib.items():
        if k.rsplit("}", 1)[-1] == nombre:
            return v
    return default


def num(texto, default=0):
    return int(texto, 0) if texto not in (None, "") else default


def children(el, nombre):
    return [c for c in el if local(c.tag) == nombre]


def descend(el, nombre):
    return [c for c in el.iter() if local(c.tag) == nombre]


# ------------------------------------------------------------------------------------------------ DFP
class Dfp:
    """Un DFP: un `.atpack` (ZIP), una carpeta con `.atpack` o la carpeta ya extraida."""

    def __init__(self, ruta):
        ruta = pathlib.Path(ruta)
        self.zips = []
        self.dirs = []
        if ruta.is_file() and ruta.suffix.lower() == ".atpack":
            self.zips.append(zipfile.ZipFile(ruta))
        elif ruta.is_dir():
            for pack in sorted(ruta.glob("*.atpack")):
                # los duplicados «nombre (1).atpack» se saltan
                if not re.search(r" \(\d+\)\.atpack$", pack.name, re.I):
                    self.zips.append(zipfile.ZipFile(pack))
            if (ruta / "edc").is_dir():
                self.dirs.append(ruta)
            self.dirs.extend(p for p in ruta.glob("*/edc/..") if p.is_dir())
        else:
            raise SystemExit(f"no existe {ruta}")
        if not self.zips and not self.dirs:
            raise SystemExit(f"{ruta}: no hay ningun .atpack ni carpeta edc/")

    def chips(self):
        out = {}
        for z in self.zips:
            for n in z.namelist():
                m = re.fullmatch(r"edc/(PIC[0-9A-Z]+)\.PIC", n)
                if m:
                    out[m.group(1)] = (z, n)
        for d in self.dirs:
            for p in (d / "edc").glob("PIC*.PIC"):
                if re.fullmatch(r"PIC[0-9A-Z]+", p.stem):
                    out[p.stem] = (None, p)
        return out

    def ini(self, chip):
        """El `.ini` de XC8 del chip (xc8/pic/dat/ini/<chip sin PIC>.ini) como {CLAVE: valor}; {} si el DFP no lo trae."""
        nombre = f"xc8/pic/dat/ini/{chip[3:].lower()}.ini"
        texto = None
        for z in self.zips:
            if nombre in z.namelist():
                texto = z.read(nombre).decode("utf-8", "replace")
        for d in self.dirs:
            if (d / nombre).is_file():
                texto = (d / nombre).read_text(encoding="utf-8", errors="replace")
        datos = {}
        for linea in (texto or "").splitlines():
            if linea.startswith("#") or "=" not in linea:
                continue
            clave, valor = linea.split("=", 1)
            datos.setdefault(clave.strip(), valor.strip())
        return datos

    def read(self, chip):
        chips = self.chips()
        if chip not in chips:
            raise SystemExit(f"{chip} no esta en este DFP (use --list para ver los chips)")
        z, n = chips[chip]
        return (z.read(n) if z else pathlib.Path(n).read_bytes()), (z.filename if z else str(n))


# ------------------------------------------------------------------------------------------------ lectura del EDC
class Chip:
    def __init__(self, xml, origen):
        self.root = ET.fromstring(xml)
        self.origen = origen
        r = self.root
        self.name = attr(r, "name")
        self.arch = attr(r, "arch")
        if self.arch != "16xxxx":
            raise SystemExit(f"{self.name}: arquitectura '{self.arch}'; solo se admite la gama media clasica (16xxxx)")
        arch = descend(r, "MemTraits")[0]
        self.stack = num(attr(arch, "hwstackdepth"), 8)
        code = [c for c in descend(r, "CodeSector") if attr(c, "issection") == "true" and re.match(r"PROG", attr(c, "sectionname", ""))]
        self.words = max((num(attr(c, "endaddr")) for c in code), default=0)
        ee = descend(r, "EEDataSector")
        self.eeprom = (num(attr(ee[0], "endaddr")) - num(attr(ee[0], "beginaddr"))) if ee else 0
        self.sfrs = self._sfrs()
        self.gprs = [(num(attr(g, "bank")), num(attr(g, "beginaddr")), num(attr(g, "endaddr")), attr(g, "shadowidref"), attr(g, "regionid")) for g in descend(r, "GPRDataSector")]
        self.pins = self._pins()
        self.config = descend(r, "DCRDef")
        self.userid = [(num(attr(u, "beginaddr")), num(attr(u, "endaddr"))) for u in descend(r, "UserIDSector")]

    def _sfrs(self):
        """[(banco, inicio, fin_exclusivo, [Mirror], [SFRDef])] por sector."""
        out = []
        for s in descend(self.root, "SFRDataSector"):
            defs = children(s, "SFRDef") + [d for j in children(s, "JoinedSFRDef") for d in children(j, "SFRDef")]
            out.append((num(attr(s, "bank")), num(attr(s, "beginaddr")), num(attr(s, "endaddr")), children(s, "Mirror"), defs, attr(s, "regionid")))
        return out

    def _pins(self):
        lista = descend(self.root, "PinList")
        pins = []
        if lista:
            for p in children(lista[0], "Pin"):
                pins.append([attr(v, "name") for v in children(p, "VirtualPin")])
        return pins


def limpio(nombre):
    """Un nombre de bit es un identificador y va como en el datasheet: `GO/nDONE` -> `GO_DONE`, `nPD` -> `PD`, `nRBPU` -> `RBPU`."""
    nombre = re.sub(r"\W+", "_", (nombre or "").replace("/n", "_")).strip("_")
    if re.match(r"n[A-Z]", nombre):
        nombre = nombre[1:]
    return nombre or None


def posiciones(modo, campo):
    """[(campo, bit_inicial)] de un modo del EDC. El EDC no da la posicion de un campo: se reparten en orden desde el bit 0 y cada
    `AdjustPoint` salta (o retrocede, si es negativo) `offset` bits; el campo de la PIC16F628A `FOSC` ocupa 5 bits y un `AdjustPoint -3`
    vuelve atras para colocar `WDTE` dentro de su hueco."""
    out, cursor = [], 0
    for el in modo:
        if local(el.tag) == "AdjustPoint":
            cursor += num(attr(el, "offset"))
        elif local(el.tag) == campo:
            out.append((el, cursor))
            cursor += num(attr(el, "nzwidth"), 1)
    return out


def bit_names(sfr):
    """Nombre de cada uno de los 8 bits de un SFR. El primer modo que da nombre a un bit (el del datasheet, `DS.0`) manda; los campos de varios
    bits no nombran bits sueltos, pero el otro modo (`LT.0`) trae PS0, PS1... y los completa."""
    bits = [None] * 8
    modos = [m for lista in children(sfr, "SFRModeList") for m in children(lista, "SFRMode")]
    for modo in modos:
        for f, inicio in posiciones(modo, "SFRFieldDef"):
            name = limpio(attr(f, "name"))
            if name and num(attr(f, "nzwidth"), 1) == 1 and inicio < 8 and bits[inicio] is None and name not in bits:
                bits[inicio] = name
    return bits


def por_text(texto):
    texto = (texto or "--------")[-8:].rjust(8, "-")
    texto = "".join(c if c in "01xuq-" else "x" for c in texto.lower())
    return texto[:4] + " " + texto[4:]


# ------------------------------------------------------------------------------------------------ generacion
def registros(chip):
    """registers.json + las zonas SFR de memory.json (rangos por banco)."""
    tamano_banco = 128
    regs = {}
    orden = []
    cubierto = {}  # direccion -> nombre
    for banco, ini, fin, mirrors, defs, _ in sorted(chip.sfrs, key=lambda s: s[1]):
        base = banco * tamano_banco
        for m in mirrors:
            # el espejo de `nzsize` direcciones desde `_addr` repite las de la misma posicion en el banco que cita
            pass
        for d in defs:
            nombre = attr(d, "name")
            direccion = num(attr(d, "_addr"))
            ancho = num(attr(d, "nzwidth"), 8)
            if local(d.tag) == "JoinedSFRDef":
                continue
            if nombre not in regs:
                regs[nombre] = {"name": nombre, "addresses": [], "bits": bit_names(d), "por": por_text(attr(d, "por")), "page": 1, "_def": d, "_width": ancho}
                orden.append(nombre)
            if direccion not in regs[nombre]["addresses"]:
                regs[nombre]["addresses"].append(direccion)
            cubierto[direccion] = nombre
    # espejos: INDF, PCL, STATUS, FSR, PCLATH, INTCON (y a veces TMR0 y PORTB) se ven en otros bancos; `regionidref` dice de que banco se copian
    base_de = {rid: banco * 128 for banco, _, _, _, _, rid in chip.sfrs}
    for banco, ini, fin, mirrors, defs, _ in chip.sfrs:
        for m in mirrors:
            destino = num(attr(m, "_addr"))
            for i in range(num(attr(m, "nzsize"), 1)):
                origen = base_de.get(attr(m, "regionidref"), 0) + ((destino + i) & 0x7F)
                nombre = cubierto.get(origen)
                if nombre and (destino + i) not in regs[nombre]["addresses"]:
                    regs[nombre]["addresses"].append(destino + i)
                    cubierto[destino + i] = nombre
    for nombre in orden:
        regs[nombre]["addresses"].sort()
    return regs, orden, cubierto


def zonas_datos(chip):
    """memory.json: bancos, SFR por banco, GPR propias (juntando las contiguas) y zona comun con sus espejos."""
    bancos = max(s[0] for s in chip.sfrs) + 1
    if bancos & (bancos - 1):
        bancos = 1 << bancos.bit_length()
    tam = 128
    sfr = []
    for b in range(bancos):
        sector = [s for s in chip.sfrs if s[0] == b]
        base = b * tam
        sfr.append({"start": f"0x{base:03X}", "end": f"0x{(max(s[2] for s in sector) if sector else base + 1) - 1:03X}"})
    propias = {}
    for banco, ini, fin, sombra, _ in sorted(chip.gprs, key=lambda g: g[1]):
        if sombra:
            continue
        rangos = propias.setdefault(banco, [])
        if rangos and rangos[-1][1] == ini:
            rangos[-1] = (rangos[-1][0], fin)
        else:
            rangos.append((ini, fin))
    sombras = [g for g in chip.gprs if g[3]]
    comun = None
    if sombras:
        origen = next((g for g in chip.gprs if g[4] == sombras[0][3]), None)
        if origen:
            comun = (origen[1], origen[2], [g[1] for g in sombras])
    return bancos, tam, sfr, propias, comun


# nombres de funcion del EDC -> los que usan los packs (y PIC-AS)
RENOMBRAR = {"NMCLR": "MCLR", "NSS": "SS", "CLKI": "CLKIN", "CLKO": "CLKOUT", "T1OSCI": "T1OSI", "T1OSCO": "T1OSO"}


def pines(chip):
    """pins.json: un encapsulado con las funciones de cada pin."""
    pins = []
    for numero, nombres in enumerate(chip.pins, start=1):
        pin = {"number": numero}
        funciones = []
        puerto = None
        for n in nombres:
            m = re.fullmatch(r"R([A-Z])(\d)", n) or re.fullmatch(r"(G)P(\d)", n)
            if m and puerto is None:
                puerto = (m.group(1) if n.startswith("R") else "GP", int(m.group(2)), n)
            elif n.upper() in ("VDD", "VSS"):
                pin.update({"name": n.upper(), "power": True})
            else:
                funciones.append(RENOMBRAR.get(n.upper(), n.upper()))
        if puerto:
            pin.update({"name": puerto[2], "port": puerto[0], "bit": puerto[1]})
            if "MCLR" in funciones and "VPP" in funciones:
                pin["input_only"] = True
        elif "name" not in pin:
            # pin dedicado (MCLR, OSC1, OSC2): se llama como su primera funcion, que tambien se conserva en `functions`
            pin["name"] = funciones[0] if funciones else f"PIN{numero}"
        if funciones:
            pin["functions"] = funciones
        pins.append(pin)
    return pins


def campo_config(f, inicio):
    """Un DCRFieldDef que empieza en el bit `inicio` -> campo de config.json. Su `mask` dice que bits de su tramo usa (FOSC de la PIC16F628A:
    0x13 = bits 0, 1 y 4); los separados del primer tramo contiguo van en `extra_bits`."""
    mask = num(attr(f, "mask"), (1 << num(attr(f, "nzwidth"), 1)) - 1)
    bits = [i for i in range(16) if mask >> i & 1]
    ancho = 1
    while ancho < len(bits) and bits[ancho] == bits[0] + ancho:
        ancho += 1
    nombres, valores = {}, {}
    for s in children(f, "DCRFieldSemantic"):
        cname = attr(s, "cname")
        m = re.search(r"==\s*(0x[0-9a-fA-F]+|\d+)", attr(s, "when", ""))
        if not m or not cname:
            continue
        v = compactar(int(m.group(1), 0), mask)
        nombres[cname] = str(v)
        valores[str(v)] = attr(s, "desc", "") or cname
    for v in range(1 << len(bits)):
        valores.setdefault(str(v), "sin descripcion en el EDC")
    campo = {"name": attr(f, "cname") or attr(f, "name"), "lsb": inicio + bits[0], "width": ancho}
    if bits[ancho:]:
        campo["extra_bits"] = [inicio + b for b in bits[ancho:]]
    campo["names"] = nombres
    campo["values"] = dict(sorted(valores.items(), key=lambda kv: int(kv[0])))
    return campo


def compactar(valor, mask):
    """Quita de `valor` los bits que `mask` no usa (los deja del menos al mas significativo)."""
    out, i = 0, 0
    for b in range(16):
        if mask >> b & 1:
            out |= (valor >> b & 1) << i
            i += 1
    return out


def config(chip, regs):
    palabras = []
    for d in chip.config:
        campos = []
        for modo in descend(d, "DCRMode"):
            # los campos ocultos (Reserved, BG: calibracion) ocupan sus bits pero no se ofrecen
            for f, inicio in posiciones(modo, "DCRFieldDef"):
                if attr(f, "ishidden") != "true" and attr(f, "name") != "Reserved":
                    campos.append(campo_config(f, inicio))
            break  # un solo modo: el del datasheet
        palabras.append({
            "name": attr(d, "name"),
            "address": f"0x{num(attr(d, 'default') and attr(d, '_addr')):04X}",
            "default": f"0x{num(attr(d, 'default'), 0x3FFF):04X}",
            "fields": campos,
        })
    ids = []
    for ini, fin in chip.userid:
        for i, a in enumerate(range(ini, fin)):
            ids.append({"name": f"IDLOC{i}", "address": f"0x{a:04X}", "mask": "0x7F"})
    return {
        "schema_version": 3,
        "source": f"EDC del DFP ({os.path.basename(chip.origen)}), edc/{chip.name}.PIC",
        "word_bits": 14,
        "space": {"start": "0x2000", "end": "0x3FFF", "note": "solo accesible durante la programacion"},
        "id_locations": ids,
        "words": palabras,
    }


def periferico(nombre, kind, desc, registros_, **extra):
    d = {"name": nombre, "kind": kind, "description": desc, "page": 1, "registers": registros_}
    d.update({k: v for k, v in extra.items() if v not in (None, [], {})})
    return d


def perifericos(chip, regs, pins):
    """peripherals.json: se deduce de los registros que existen y de las funciones de los pines."""
    tiene = lambda n: n in regs
    bit = lambda n: any(n in r["bits"] for r in regs.values())
    funciones = {}
    for p in pins:
        for f in p.get("functions", []):
            funciones[f] = p
    libres = set(funciones)
    out = []
    contadores = {}

    def toma(patron):
        cogidas = sorted(f for f in libres if re.fullmatch(patron, f))
        libres.difference_update(cogidas)
        return cogidas

    sinonimos = {"T0IF": "TMR0IF", "T0IE": "TMR0IE"}  # el EDC del PIC16F628A/876A los nombra TMR0IF/TMR0IE

    def interrupcion(flag, enable):
        flag, enable = (n if bit(n) else sinonimos.get(n, n) for n in (flag, enable))
        return [{"flag": flag, "enable": enable}] if bit(flag) and bit(enable) else []

    def pines_(lista, direccion, **kw):
        return [dict({"function": f, "direction": direccion if not isinstance(direccion, dict) else direccion.get(f, "io")}, **kw) for f in lista]

    reg = lambda *nombres: [n for n in nombres if tiene(n)]
    out.append(periferico("TIMER0", "timer", "Temporizador/contador de 8 bits con preescalador", reg("TMR0", "OPTION_REG"), bits=8,
                          interrupts=interrupcion("T0IF", "T0IE"), pins=pines_(toma(r"T0CKI"), "in", claimed_by=[])))
    contadores["timers_8bit"] = 1
    if tiene("T1CON"):
        dir1 = {"T1CKI": "in", "T1OSI": "in", "T1OSO": "out", "T1G": "in"}
        out.append(periferico("TIMER1", "timer", "Temporizador/contador de 16 bits con oscilador propio", reg("TMR1L", "TMR1H", "T1CON"), bits=16,
                              enable=["TMR1ON"] if bit("TMR1ON") else [], interrupts=interrupcion("TMR1IF", "TMR1IE"), pins=pines_(toma(r"T1CKI|T1OSI|T1OSO|T1G"), dir1)))
        contadores["timers_16bit"] = 1
    if tiene("T2CON"):
        out.append(periferico("TIMER2", "timer", "Temporizador de 8 bits con registro de periodo", reg("TMR2", "T2CON", "PR2"), bits=8,
                              enable=["TMR2ON"] if bit("TMR2ON") else [], interrupts=interrupcion("TMR2IF", "TMR2IE")))
        contadores["timers_8bit"] += 1
    if tiene("ADCON0"):
        canales = toma(r"AN\d+")
        ref = toma(r"VREF[+-]")
        bits_adc = 10 if tiene("ADRESL") or tiene("ADRESH") else 8
        out.append(periferico("ADC", "analog", "Convertidor analogico-digital", reg("ADCON0", "ADCON1", "ADRESH", "ADRESL", "ANSEL", "ANSELH"), bits=bits_adc,
                              enable=["ADON"] if bit("ADON") else [], interrupts=interrupcion("ADIF", "ADIE"), pins=pines_(canales + ref, "analog")))
        contadores["adc_channels"] = len(canales)
        contadores["adc_bits"] = bits_adc
    if tiene("CMCON") or tiene("CM1CON0"):
        regs_cmp = reg("CMCON", "CMCON0", "CMCON1", "CM1CON0", "CM2CON0", "CM2CON1", "SRCON")
        pines_cmp = toma(r"C\d*(IN|OUT)[+-]?\w*[+-]?|CIN[+-]|COUT|CMP\d")
        habilitar = [b for b in ("C1ON", "C2ON") if bit(b)]
        d = {f: ("out" if f.endswith("OUT") or f.startswith("CMP") else "analog") for f in pines_cmp}
        # los pines AN que usa el comparador ya los posee el ADC; los comparadores sin ADC (PIC16F628A) se quedan con ellos
        extras = toma(r"AN\d+") if not tiene("ADCON0") else []
        d.update({f: "analog" for f in extras})
        out.append(periferico("COMPARATORS", "analog", "Comparadores analogicos", regs_cmp, enable=habilitar,
                              interrupts=interrupcion("CMIF", "CMIE") or interrupcion("C1IF", "C1IE"), pins=pines_(pines_cmp + extras, d)))
        n = len(habilitar) if habilitar else (2 if tiene("CMCON") and bit("C2OUT") else 1)
        contadores["comparators"] = n
    if tiene("VRCON") or "CVREF" in libres:
        out.append(periferico("VREF", "analog", "Referencia de tension", reg("VRCON"), enable=["VREN"] if bit("VREN") else [], pins=pines_(toma(r"C?VREF"), "analog")))
    if tiene("EECON1"):
        out.append(periferico("EEPROM", "memory", "Memoria de datos EEPROM", reg("EEDATA", "EEDAT", "EEADR", "EEDATH", "EEADRH", "EECON1", "EECON2"),
                              interrupts=interrupcion("EEIF", "EEIE")))
    if tiene("CCP1CON"):
        usa = [n for n in ("TIMER1", "TIMER2") if any(o["name"] == n for o in out)]
        eccp = tiene("PWM1CON") or tiene("ECCPAS")
        nombre = "ECCP" if eccp else "CCP1"
        pines_ccp = toma(r"CCP1|P1[A-D]")
        out.append(periferico(nombre, "ccp", "Captura/comparacion/PWM" + (" mejorado" if eccp else ""), reg("CCP1CON", "CCPR1L", "CCPR1H", "PWM1CON", "ECCPAS", "PSTRCON"),
                              interrupts=interrupcion("CCP1IF", "CCP1IE"), pins=pines_(pines_ccp, {"CCP1": "io"}), uses=usa))
        contadores["eccp" if eccp else "ccp"] = 1
    if tiene("CCP2CON"):
        usa = [n for n in ("TIMER1", "TIMER2") if any(o["name"] == n for o in out)]
        out.append(periferico("CCP2", "ccp", "Captura/comparacion/PWM", reg("CCP2CON", "CCPR2L", "CCPR2H"), interrupts=interrupcion("CCP2IF", "CCP2IE"),
                              pins=pines_(toma(r"CCP2"), "io"), uses=usa))
        contadores["ccp"] = contadores.get("ccp", 0) + 1
    if tiene("TXSTA"):
        mejorado = tiene("BAUDCTL")
        out.append(periferico("EUSART" if mejorado else "USART", "serial", "Transmisor/receptor serie " + ("EUSART" if mejorado else "USART"),
                              reg("TXSTA", "RCSTA", "BAUDCTL", "SPBRG", "SPBRGH", "TXREG", "RCREG"), enable=["SPEN"] if bit("SPEN") else [],
                              interrupts=interrupcion("RCIF", "RCIE") + interrupcion("TXIF", "TXIE"), pins=pines_(toma(r"TX|RX|CK|DT"), {"TX": "out", "RX": "in"})))
        contadores["eusart" if mejorado else "usart"] = 1
    if tiene("SSPCON"):
        out.append(periferico("MSSP", "serial", "Puerto serie sincrono (SPI o I2C)", reg("SSPCON", "SSPCON2", "SSPSTAT", "SSPBUF", "SSPADD", "SSPMSK"),
                              enable=["SSPEN"] if bit("SSPEN") else [], interrupts=interrupcion("SSPIF", "SSPIE") + interrupcion("BCLIF", "BCLIE"),
                              pins=pines_(toma(r"SCK|SDI|SDO|SS|SCL|SDA"), {"SDI": "in", "SDO": "out", "SS": "in"}), modes=["SPI", "I2C"]))
        contadores["mssp"] = 1
    if tiene("PCON") and bit("ULPWUE") and "ULPWU" in libres:
        out.append(periferico("ULPWU", "system", "Despertar de ultra bajo consumo", reg("PCON"), enable=["ULPWUE"], interrupts=interrupcion("ULPWUIF", "ULPWUIE"), pins=pines_(toma(r"ULPWU"), "analog")))
    out.append(periferico("OSCILLATOR", "system", "Oscilador y reloj", reg("OSCCON", "OSCTUNE", "PCON", "OSCCAL"), interrupts=interrupcion("OSFIF", "OSFIE"),
                          pins=pines_(toma(r"OSC[12]|CLKIN|CLKOUT"), {"OSC1": "in", "OSC2": "out", "CLKIN": "in", "CLKOUT": "out"})))
    out.append(periferico("EXT_INT", "interrupt", "Interrupcion externa", reg("INTCON", "OPTION_REG"), interrupts=interrupcion("INTF", "INTE"), pins=pines_(toma(r"INT"), "in")))
    cambio = ("RBIF", "RBIE") if bit("RBIF") else ("GPIF", "GPIE") if bit("GPIF") else None
    if cambio:
        out.append(periferico("PORT_CHANGE", "interrupt", "Interrupcion por cambio en el puerto", reg("INTCON", "IOCB", "IOC", "WPUB", "WPU", "OPTION_REG"), interrupts=interrupcion(*cambio)))
    out.append(periferico("WDT", "system", "Temporizador perro guardian", reg("WDTCON", "OPTION_REG"), enable=["SWDTEN"] if bit("SWDTEN") else []))
    out.append(periferico("PROGRAMMING", "system", "Programacion serie y reset", [], pins=pines_(toma(r"MCLR|VPP|PGM|PGC|PGD|ICSP(CLK|DAT)"), "in")))
    if libres:
        print(f"  aviso: funciones de pin sin periferico conocido, se agrupan en OTHER: {sorted(libres)}")
        out.append(periferico("OTHER", "system", "Funciones de pin sin clasificar (revisar a mano)", [], pins=pines_(sorted(libres), "io")))
    # un periferico sin pines ni nada util no aporta, pero se conserva si tiene registros; WDT/PORT_CHANGE pueden quedar vacios
    return out, contadores


def sfr_zona(chip, regs, cubierto, bancos, tam, sfr):
    """Direcciones de las zonas SFR sin registro (registers.json `unimplemented`)."""
    vacias = []
    for b, rango in enumerate(sfr):
        ini, fin = int(rango["start"], 16), int(rango["end"], 16)
        for a in range(ini, fin + 1):
            if a not in cubierto:
                vacias.append(a)
    return vacias


def construir(chip, atpack):
    regs, orden, cubierto = registros(chip)
    bancos, tam, sfr, propias, comun = zonas_datos(chip)
    pins = pines(chip)
    puerto_gp = any(p.get("port") == "GP" for p in pins)
    per, cuentas = perifericos(chip, regs, pins)
    gpr_rangos, hueco = [], []
    ram = 0
    for b in range(bancos):
        for i, f in propias.get(b, []):
            gpr_rangos.append({"start": f"0x{i:03X}", "end": f"0x{f - 1:03X}"})
            ram += f - i
    # huecos: lo que ni SFR ni GPR ni espejo cubre en cada banco
    cubiertos = set()
    for r in sfr:
        cubiertos.update(range(int(r["start"], 16), int(r["end"], 16) + 1))
    for g in gpr_rangos:
        cubiertos.update(range(int(g["start"], 16), int(g["end"], 16) + 1))
    if comun:
        for m in comun[2]:
            cubiertos.update(range(m, m + comun[1] - comun[0]))
    huecos = []
    for b in range(bancos):
        base = b * tam
        a = base
        while a < base + tam:
            if a not in cubiertos:
                ini = a
                while a < base + tam and a not in cubiertos:
                    a += 1
                huecos.append({"start": f"0x{ini:03X}", "end": f"0x{a - 1:03X}"})
            else:
                a += 1
    seleccion = [b for b in ("RP0", "RP1") if b in regs["STATUS"]["bits"]]
    memory = {
        "schema_version": 2,
        "program": {"words": chip.words, "word_bits": 14, "reset_vector": "0x0000", "interrupt_vector": "0x0004", "stack_levels": chip.stack, "source": f"EDC del DFP ({chip.name}.PIC)"},
        "data": {
            "banks": bancos, "bank_size": tam, "sfr": sfr, "unimplemented": huecos,
            "bank_select": {"register": "STATUS", "bits": seleccion},
            "gpr": gpr_rangos,
            "common": {"start": f"0x{comun[0]:03X}", "end": f"0x{comun[1] - 1:03X}", "mirrors": [f"0x{m:03X}" for m in comun[2]]} if comun else {"start": "0x000", "end": "0x000", "mirrors": []},
            "ram_bytes": ram, "source": f"EDC del DFP ({chip.name}.PIC)",
        },
        "eeprom": {"bytes": chip.eeprom},
    }
    if not comun:
        memory["data"]["common"] = {"start": f"0x{gpr_rangos[-1]['start'][2:]}", "end": gpr_rangos[-1]["end"], "mirrors": []}
    registers = {
        "schema_version": 1,
        "source": f"EDC del DFP ({chip.name}.PIC); `page` no viene en el EDC y vale 1",
        "unimplemented": [f"0x{a:03X}" for a in sfr_zona(chip, regs, cubierto, bancos, tam, sfr)],
        "registers": [],
    }
    for n in orden:
        r = regs[n]
        item = {"name": n, "addresses": [f"0x{a:03X}" for a in r["addresses"]], "bits": r["bits"], "por": r["por"], "page": 1}
        if n in ("INDF", "EECON2"):
            item["physical"] = False
        registers["registers"].append(item)
    io = sum(1 for p in pins if p.get("port") and not p.get("input_only"))
    peripherals_count = {"eeprom_bytes": chip.eeprom, **cuentas}
    peripherals_count = {k: v for k, v in peripherals_count.items() if v}
    grupo = re.match(r"PIC(\d+)", chip.name).group(1)
    device = {
        "schema_version": 1,
        "name": chip.name,
        "vendor": "Microchip",
        "family": f"PIC{grupo} mid-range (PIC14)",
        "cpu": {"core": "pic14", "data_bits": 8, "instruction_bits": 14, "instruction_count": 35, "max_clock_hz": 20000000, "clocks_per_instruction": 4,
                "default_clock_hz": 4000000, "vdd_min_uv": 2000000, "vdd_max_uv": 5500000},
        "io_pins": io,
        "peripherals": peripherals_count,
        "pyxpic": {"support_level": "experimental", "max_int_bits": 32},
        "sources": [
            f"EDC del DFP de Microchip: {os.path.basename(atpack)} (edc/{chip.name}.PIC)",
            "Generado por devices/pack_from_dfp.py. El EDC no trae paginas del datasheet, frecuencia maxima ni tension de alimentacion: max_clock_hz (20 MHz), "
            "default_clock_hz (4 MHz) y vdd_min_uv/vdd_max_uv son los tipicos de la gama y hay que confirmarlos con el datasheet del chip. peripherals.json se dedujo de los registros.",
        ],
    }
    # el EDC lista los pines en el orden de un encapsulado que no nombra: en los de hasta 28 pines es el PDIP; en los demas (44 pines del 16F887) no se sabe
    paquete = f"{'PDIP' if len(pins) <= 28 else 'PKG'}{len(pins)}"
    pins_json = {"schema_version": 1, "packages": [{"name": paquete, "pin_count": len(pins), "source": f"EDC del DFP ({chip.name}.PIC, PinList): numeracion en el orden del EDC; comprueba el encapsulado con el datasheet", "pins": pins}]}
    peripherals = {"schema_version": 1, "source": f"deducido de los registros y pines del EDC de {chip.name} (sin paginas del datasheet)", "peripherals": per}
    cfg = config(chip, regs)
    archivos = {"device.json": device, "memory.json": memory, "pins.json": pins_json, "config.json": cfg, "registers.json": registers, "peripherals.json": peripherals}
    osc = oscilador(chip, regs, pins, cfg)
    if osc:
        archivos["oscillator.json"] = osc
    return archivos, puerto_gp


def oscilador(chip, regs, pins, cfg):
    """oscillator.json de un PIC sin OSCCON y con oscilador interno de frecuencia fija (PIC12F675, PIC16F630...): sin el, el compilador no ofrece `Internal`.
    Los limites de frecuencia de cada modo son los tipicos de la gama media (LP hasta 200 kHz, XT hasta 4 MHz, HS hasta 20 MHz); confirmalos con el datasheet."""
    if "OSCCON" in regs:
        return None
    nombres = {}
    for w in cfg["words"]:
        for c in w.get("fields", []):
            if c["name"] == "FOSC":
                nombres = c["names"]
    interno = [n for n in nombres if n in ("INTRCIO", "INTOSCIO", "INTRC_NOCLKOUT")]
    if not interno:
        return None
    pin = lambda f: next((p["name"] for p in pins if f in p.get("functions", [])), None)
    osc1, osc2, clkout = pin("OSC1"), pin("OSC2"), pin("CLKOUT")
    externo = lambda modo, fosc, fuentes, lo, hi, usa: {"mode": modo, "fosc": fosc, "sources": fuentes, "min_hz": lo, "max_hz": hi, "pins": [[p, f] for p, f in usa if p]}
    modos = []
    for modo, lo, hi in (("LP", 1, 200000), ("XT", 100000, 4000000), ("HS", 1000000, 20000000)):
        if modo in nombres:
            modos.append(externo(modo, modo, ["Crystal", "Resonator"], lo, hi, [(osc1, "OSC1"), (osc2, "OSC2")]))
    if "EC" in nombres:
        modos.append(externo("EC", "EC", ["External"], 1, 20000000, [(osc1, "CLKIN")]))
    rc = next((n for n in nombres if n.startswith("EXTRC") and n.endswith("IO")), None)
    if rc:
        modos.append(externo("RC", rc, ["RC"], 1, 20000000, [(osc1, "OSC1")]))
    # la variante del mismo modo con CLKOUT en la pata OSC2 (INTRCCLK junto a INTRCIO, EXTRCCLK junto a EXTRCIO): el configurador la ofrece, asi que el pack la declara
    salida = []
    if clkout:
        con_clkout = lambda prefijo: next((n for n in nombres if n.startswith(prefijo) and n.endswith(("CLK", "CLKOUT")) and not n.endswith("NOCLKOUT")), None)
        encendido = con_clkout("INT")
        if encendido:
            salida.append({"mode": "INTOSC", "off": interno[0], "on": encendido, "pin": [clkout, "CLKOUT"]})
        encendido_rc = con_clkout("EXTRC")
        if rc and encendido_rc:
            salida.append({"mode": "RC", "off": rc, "on": encendido_rc, "pin": [clkout, "CLKOUT"]})
    # calibracion de fabrica: el PIC guarda la constante como RETLW en la ultima palabra de programa y el arranque la carga en OSCCAL (OSCHOW=RETLW en el .ini de XC8)
    ini = getattr(chip, "ini", {})
    calibracion = None
    if ini.get("OSCHOW", "").upper() == "RETLW" and ini.get("OSCCAL") and ini.get("ROMSIZE"):
        entero = lambda s: int(s.replace("0x", ""), 16)
        calibracion = {"how": "retlw", "register": "OSCCAL", "address": f"0x{entero(ini['OSCCAL']):02X}", "word": f"0x{entero(ini['ROMSIZE']) - 1:03X}"}
    return {
        "schema_version": 1,
        "sources": [f"EDC del DFP ({chip.name}.PIC): valores de FOSC. Sin OSCCON: el oscilador interno es de 4 MHz fijos (se calibra con OSCCAL). Los limites de frecuencia de cada modo son los tipicos de la gama; confirmalos con el datasheet."],
        "internal": {"fosc": interno[0], "reset_hz": 4000000, "reset_ircf": 6, "frequencies": [{"hz": 4000000, "ircf": 6}], **({"calibration": calibracion} if calibracion else {})},
        "modes": modos,
        "clock_output": salida,
    }


def escribir(destino, archivos, force):
    if destino.exists() and any(destino.iterdir()) and not force:
        raise SystemExit(f"{destino} ya existe; usa --force para sobrescribir device/memory/pins/config/registers/peripherals")
    destino.mkdir(parents=True, exist_ok=True)
    for nombre, datos in archivos.items():
        (destino / nombre).write_text(json.dumps(datos, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("dfp", help=".atpack, carpeta con .atpack o carpeta del DFP extraido")
    ap.add_argument("chips", nargs="*", help="PIC a generar, p. ej. PIC12F675")
    ap.add_argument("--list", action="store_true", help="lista los chips del DFP y sale")
    ap.add_argument("--out", default=str(pathlib.Path(__file__).parent), help="carpeta de Device Packs (por defecto devices/)")
    ap.add_argument("--force", action="store_true", help="sobrescribe un pack que ya existe")
    a = ap.parse_args()
    dfp = Dfp(a.dfp)
    if a.list:
        for n in sorted(dfp.chips()):
            print(n)
        return
    if not a.chips:
        ap.error("indica al menos un PIC o usa --list")
    for nombre in a.chips:
        nombre = nombre.upper() if nombre.upper().startswith("PIC") else "PIC" + nombre.upper()
        xml, origen = dfp.read(nombre)
        chip = Chip(xml, origen)
        chip.ini = dfp.ini(nombre)
        archivos, gp = construir(chip, origen)
        destino = pathlib.Path(a.out) / nombre.lower()
        escribir(destino, archivos, a.force)
        print(f"{nombre}: {destino}" + ("  (puerto GPIO: ver docs/device-packs.md)" if gp else ""))


if __name__ == "__main__":
    main()
