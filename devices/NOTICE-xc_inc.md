# Archivos derivados del DFP de Microchip (`devices/*/xc_inc.json`, `devices/*/include/*.h`)

Los archivos `xc_inc.json` contienen nombres y valores extraídos del **PIC16Fxxx Device Family Pack** de Microchip
(`xc8/pic/include/proc/pic16f*.inc`), Copyright (c) Microchip Technology Inc. and its subsidiaries.

Los `devices/*/include/pic16f*.h` (encabezados de C de cada dispositivo) son copias **sin cambios** de
`xc8/pic/include/proc/` del DFP 1.9.176, con su aviso de copyright y de licencia.

Se distribuyen bajo la **licencia Apache 2.0** (texto en [LICENSE-Apache-2.0.txt](LICENSE-Apache-2.0.txt)), no bajo la
licencia MIT del resto del repositorio. Cambios en los `xc_inc.json` respecto al original: solo se conservan los `equ` y `#define`, convertidos
a JSON por [xc_inc_from_dfp.py](xc_inc_from_dfp.py).

Microchip no patrocina ni respalda PyxPic.
