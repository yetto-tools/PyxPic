"""Sonda de PIC-AS: un programa pequeno por directiva o instruccion, ensamblado con pic-as real y con `pyxpic asm`; compara el .hex.

Uso: PYXPIC_TEST_PIC_AS=<pic-as> PYXPIC_TEST_XC8_DFP=<dfp>/xc8 python tools/probe_as.py   (cargo build -p pyxpic-cli antes).
Las filas con BRECHA son lo que falta. Los casos que dan ERR en pic-as (ALIGN sin psect, ELSIF, FNROOT, INCLUDE) son defectos de la sonda.
"""
import subprocess, os, sys, tempfile, re

PICAS = os.environ.get("PYXPIC_TEST_PIC_AS", "pic-as")
DFP = os.environ["PYXPIC_TEST_XC8_DFP"]  # la carpeta xc8 del DFP (el .atpack es un zip: se extrae su carpeta xc8/)
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
PYX = os.path.join(ROOT, "target", "debug", "pyxpic.exe" if os.name == "nt" else "pyxpic")
DEV = os.path.join(ROOT, "devices")
W = tempfile.mkdtemp(prefix="probe_as_")

HEAD = "PROCESSOR 16F887\n#include <xc.inc>\nCONFIG FOSC=INTRC_NOCLKOUT, WDTE=OFF, LVP=OFF\n"
BODY = lambda body, data="": f"{HEAD}{data}\nPSECT resetVec,class=CODE,delta=2\nresetVec:\n    goto start\nPSECT code,class=CODE,delta=2\nstart:\n{body}\nloop:\n    goto loop\nEND resetVec\n"

CASES = {
 "movlw/addlw literal": "    movlw 5\n    addlw 0x10",
 "EQU": "val EQU 7\n    movlw val",
 "SET": "val SET 3\n    movlw val\nval SET 4\n    movlw val",
 "DB": "    goto skip\n    DB 1,2,3\nskip:\n    nop",
 "DW": "    goto skip\n    DW 0x1234,0x2ABC\nskip:\n    nop",
 "DS in udata": None,
 "ORG": "    nop\n    ORG 0x20\n    nop",
 "ALIGN": "    nop\n    ALIGN 4\n    nop",
 "IF/ELSE/ENDIF": "flag EQU 1\n    IF flag\n    movlw 1\n    ELSE\n    movlw 2\n    ENDIF",
 "IF eq/ELSIF": "x EQU 2\n    IF x eq 1\n    movlw 1\n    ELSIF x eq 2\n    movlw 2\n    ELSE\n    movlw 3\n    ENDIF",
 "REPT": "    REPT 3\n    nop\n    ENDM",
 "IRP": "    IRP v,1,2,3\n    movlw v\n    ENDM",
 "IRPC": "    IRPC c,abc\n    nop\n    ENDM",
 "MACRO": "put MACRO a,b\n    movlw a\n    movwf b\n    ENDM\n    put 5,0x20",
 "MACRO local": "m1 MACRO\n    LOCAL lbl\nlbl:\n    nop\n    goto lbl\n    ENDM\n    goto go\n    m1\ngo:\n    nop",
 "BANKSEL": "    BANKSEL TRISD\n    clrf TRISD",
 "BANKISEL": "    BANKISEL 0x120\n    movlw 0x20\n    movwf FSR",
 "PAGESEL": "    PAGESEL start\n    goto start",
 "operators": "    movlw (3+4)*2\n    movlw 0x10 | 0x01\n    movlw 0xFF & 0x0F\n    movlw 1 << 3\n    movlw high(0x1234)\n    movlw low(0x1234)",
 "number formats": "    movlw 0x1F\n    movlw 1Fh\n    movlw 0b1010\n    movlw 17o\n    movlw 'A'\n    movlw 10",
 "string DB": "    goto skip\n    DB 'H','i',0\nskip:\n    nop",
 "DW expr": "    goto skip\n    DW start,loop\nskip:\n    nop",
 "ERROR": None,
 "MESSG": "    MESSG \"hola\"\n    nop",
 "TITLE/SUBTITLE/LIST": "    TITLE \"t\"\n    SUBTITLE \"s\"\n    LIST\n    nop",
 "GLOBAL": "    GLOBAL start\n    nop",
 "INCLUDE": None,
 "FNCALL/FNROOT": "    FNROOT start\n    nop",
 "DABS": None,
 "SIGNAT": "    SIGNAT start,4096\n    nop",
 "bit ops": "    bsf PORTB,0\n    bcf PORTB,1\n    btfsc PORTB,2\n    nop\n    btfss PORTB,3\n    nop",
 "file ops": "    movf PORTB,w\n    movwf PORTC\n    incf PORTB,f\n    decfsz PORTB,f\n    nop\n    swapf PORTB,w\n    rlf PORTB,f\n    rrf PORTB,w\n    comf PORTB,w",
 "call/return/retlw": "    call sub\n    goto go\nsub:\n    retlw 5\ngo:\n    nop",
 "PCL table": "    movlw 1\n    addwf PCL,f\n    retlw 1\n    retlw 2",
 "sleep/clrwdt/retfie": "    clrwdt\n    sleep\n    nop",
 "location $": "    goto $+1\n    nop",
 "name expressions": "x EQU 4\n    movlw x+1\n    movlw x*2\n    movlw x-1",
 "config word": None,
 "psect udata+DS": "UD: DS 4\n    movlw 1",
 "ASM macro vs name": "    clrw\n    nop",
 "preprocessor #define": "#define K 9\n    movlw K",
 "preprocessor #if": "#define A 1\n#if A\n    movlw 1\n#else\n    movlw 2\n#endif",
 "cpp macro func": "#define ADD(a,b) ((a)+(b))\n    movlw ADD(2,3)",
 "cpp macro nested/##": "#define ADD(a,b) ((a)+(b))\n#define CAT(a,b) a##b\n#define SETB(r,b) bsf r,b\n    movlw ADD( ADD(1,1) , 4 )\n    movlw CAT(0x1,5)\n    SETB(PORTB,3)",
 "cpp macro #/()/rescan": "#define F(x) x+1\n#define G F(2)*3\n#define E() 7\n#define S(a) #a\n    movlw G\n    movlw E()\n    movlw F (4)\n    goto sk\n    DB S(abc)\nsk: nop",
 "DDW": "    goto sk\n    DDW 1,0x12341234,'X'\nsk: nop",
 "DDW string": "    goto sk\n    DDW \"ab\",0\nsk: nop",
 "DQW": "    goto sk\n    DQW 2\nsk: nop",
 "DABS RAM+symbol": None,
 "DABS code": None,
 "DABS code+symbol": None,
}
# casos con datos / secciones
EXTRA = {
 "DS in udata": (BODY("    banksel counter\n    clrf counter", "PSECT udata_bank0,class=BANK0,space=1,noexec\ncounter: DS 2\n"), None),
 "ERROR": (BODY("    IF 0\n    ERROR \"x\"\n    ENDIF\n    nop"), None),
 "DABS": (BODY("    nop", "    DABS 1,0x70,4\n"), None),
 "DABS RAM+symbol": (BODY("    movlw low(foo)\n    movlw cnt\n    movwf foo", "DABS 1,0x20,4,foo\nPSECT udata_bank0,class=BANK0,space=1,noexec\ncnt: DS 2\n"), None),
 "DABS code": (BODY("    nop\n    nop", "DABS 0,0x10,4\n"), None),
 "DABS code+symbol": (BODY("    movlw low(tbl)\n    movlw high(tbl)", "DABS 0,0x10,4,tbl\n"), None),
 "config word": (BODY("    nop").replace("CONFIG FOSC=INTRC_NOCLKOUT, WDTE=OFF, LVP=OFF", "CONFIG CONFIG1=0x20D4\nCONFIG CONFIG2=0x3FFF"), None),
}

def run(cmd, cwd):
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    return p.returncode, (p.stdout + p.stderr)

def hexdata(path):
    try:
        lines = [l.strip() for l in open(path) if l.startswith(":") and l[7:9] == "00"]
        return lines
    except Exception:
        return None

results = []
for name, body in CASES.items():
    src = EXTRA[name][0] if name in EXTRA else BODY(body)
    d = os.path.join(W, re.sub(r"\W", "_", name)); os.makedirs(d, exist_ok=True)
    s = os.path.join(d, "t.s"); open(s, "w").write(src)
    rc1, out1 = run([PICAS, "-mcpu=16F887", f"-mdfp={DFP}", "-xassembler-with-cpp", "-Wl,-presetVec=0h", "t.s", "-o", "ref.hex"], d)
    ok_ref = rc1 == 0 and os.path.exists(os.path.join(d, "ref.hex"))
    env = dict(os.environ, PYXPIC_DEVICES=DEV)
    p = subprocess.run([PYX, "asm", "t.s", "-mcpu=16F887", "-Wl,-presetVec=0h", "-o", "mine.hex"], cwd=d, capture_output=True, text=True, env=env)
    ok_mine = p.returncode == 0
    same = None
    if ok_ref and ok_mine:
        a, b = hexdata(os.path.join(d, "ref.hex")), hexdata(os.path.join(d, "mine.hex"))
        # comparar solo palabras de codigo (excluye configuracion); se normaliza por direccion
        def words(lines):
            m = {}
            for l in lines or []:
                n = int(l[1:3], 16); a0 = int(l[3:7], 16); data = bytes.fromhex(l[9:9 + 2 * n])
                for i in range(0, n, 2):
                    m[(a0 + i)] = data[i] | (data[i + 1] << 8)
            return m
        wa, wb = words(a), words(b)
        same = wa == wb
        if not same:
            diff = sorted(k for k in set(wa) | set(wb) if wa.get(k) != wb.get(k))[:4]
            same = f"DIFF en {[hex(k) for k in diff]}"
    results.append((name, ok_ref, ok_mine, same, (out1.strip().splitlines() or [""])[0][:90] if not ok_ref else "", (p.stderr.strip().splitlines() or p.stdout.strip().splitlines() or [""])[0][:110] if not ok_mine else ""))

print(f"{'caso':<26}{'pic-as':<8}{'pyxpic':<8}resultado")
bad = 0
for name, r, m, same, e1, e2 in results:
    state = "igual" if same is True else (same if isinstance(same, str) else (""))
    flag = "" if (r and m and same is True) or (not r and not m) else "  <== BRECHA"
    if flag: bad += 1
    print(f"{name:<26}{'ok' if r else 'ERR':<8}{'ok' if m else 'ERR':<8}{state}{flag}")
    if r and not m: print(f"      pyxpic: {e2}")
    if not r: print(f"      pic-as: {e1}")
print(f"\n{bad} brechas de {len(results)}")
