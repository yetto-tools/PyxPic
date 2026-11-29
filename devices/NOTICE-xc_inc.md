# Nombres de `<xc.inc>` (`devices/*/xc_inc.json`)

Los archivos `xc_inc.json` contienen nombres y valores extraídos del **PIC16Fxxx Device Family Pack** de Microchip
(`xc8/pic/include/proc/pic16f*.inc`), Copyright (c) Microchip Technology Inc. and its subsidiaries.

Se distribuyen bajo la **licencia Apache 2.0** (texto en [LICENSE-Apache-2.0.txt](LICENSE-Apache-2.0.txt)), no bajo la
licencia MIT del resto del repositorio. Cambios respecto al original: solo se conservan los `equ` y `#define`, convertidos
a JSON por [xc_inc_from_dfp.py](xc_inc_from_dfp.py).

Microchip no patrocina ni respalda PyxPic.
