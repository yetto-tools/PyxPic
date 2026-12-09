# Wiki técnica de los PIC

> Generada por `node devices/wiki.js` a partir de los .atpack, de `devices/<pic>/`, de `vscode-pyxpic/mcc/variants/` y de `docs/wiki/pruebas.json`. No se edita a mano.

## Cómo se lleva el control

- **Existe**: el PIC está en un .atpack de Microchip. Registros, fusibles y patas salen de su EDC y son dato oficial.
- **Documentado**: lo que el .atpack no trae (encapsulados, límites del oscilador, frecuencias internas, tabla del ADC, datos eléctricos) está en `devices/<pic>/` o en `mcc/variants/` con su fuente.
- **Verificado**: ese dato se revisó contra el datasheet, con página citada. Lo aportado sin revisar queda «sin verificar» y el configurador lo avisa.
- **Probado**: hay una prueba en `docs/wiki/pruebas.json` (hardware, XC8, pyxpic build) o el chip está en los fixtures de `npm test`.

Para agregar un dato: se escribe en `devices/<pic>/` con su página del datasheet. Para anotar una prueba: se agrega a `pruebas.json` (con evidencia). Después: `node devices/wiki.js`.

Leyenda: ✅ verificado · 🟡 sin verificar · ❌ falta · — no aplica

## Resumen

| | PIC |
|---|---|
| En los .atpack (gama media y PIC18, versión F) | 187 |
| Todo verificado | 111 |
| Todo documentado, algo sin verificar | 0 |
| Con datos que faltan | 76 |
| Probados en hardware | 1 |
| Código del configurador compilado con XC8 | 14 |
| Compilados con pyxpic build | 3 |

## PIC10F3xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC10F320](pic/pic10f320.md) | ❌ | ❌ | ❌ | — | ❌ | — | incompleto |
| [PIC10F322](pic/pic10f322.md) | ❌ | ❌ | ❌ | — | ❌ | — | incompleto |

## PIC12F6xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC12F609](pic/pic12f609.md) | ❌ | ❌ | ❌ | — | ❌ | — | incompleto |
| [PIC12F615](pic/pic12f615.md) | ❌ | ❌ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC12F617](pic/pic12f617.md) | ❌ | ❌ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC12F629](pic/pic12f629.md) | ❌ | 🟡 | ✅ | — | ❌ | — | incompleto |
| [PIC12F635](pic/pic12f635.md) | ❌ | ❌ | ✅ | — | ❌ | — | incompleto |
| [PIC12F675](pic/pic12f675.md) | 🟡 | 🟡 | ✅ | ✅ | ❌ | unitarias | incompleto |
| [PIC12F683](pic/pic12f683.md) | ❌ | ❌ | ✅ | ✅ | ❌ | — | incompleto |

## PIC12F7xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC12F752](pic/pic12f752.md) | ❌ | ❌ | ❌ | ✅ | ❌ | unitarias | incompleto |

## PIC16F6xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F610](pic/pic16f610.md) | ❌ | ❌ | ❌ | — | ❌ | — | incompleto |
| [PIC16F616](pic/pic16f616.md) | ❌ | ❌ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F627](pic/pic16f627.md) | ❌ | ✅ | ❌ | — | ❌ | — | incompleto |
| [PIC16F627A](pic/pic16f627a.md) | ✅ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F628](pic/pic16f628.md) | ❌ | ✅ | ❌ | — | ❌ | — | incompleto |
| [PIC16F628A](pic/pic16f628a.md) | ✅ | ✅ | ✅ | — | ❌ | xc8, pyxpic, unitarias | incompleto |
| [PIC16F630](pic/pic16f630.md) | ❌ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F631](pic/pic16f631.md) | ❌ | ❌ | 🟡 | — | ❌ | — | incompleto |
| [PIC16F636](pic/pic16f636.md) | ❌ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F639](pic/pic16f639.md) | ❌ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F648A](pic/pic16f648a.md) | ✅ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F676](pic/pic16f676.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F677](pic/pic16f677.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |
| [PIC16F684](pic/pic16f684.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F685](pic/pic16f685.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |
| [PIC16F687](pic/pic16f687.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |
| [PIC16F688](pic/pic16f688.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F689](pic/pic16f689.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |
| [PIC16F690](pic/pic16f690.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |

## PIC16F7x

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F72](pic/pic16f72.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |
| [PIC16F73](pic/pic16f73.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |
| [PIC16F74](pic/pic16f74.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |
| [PIC16F76](pic/pic16f76.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |
| [PIC16F77](pic/pic16f77.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |

## PIC16F7xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F707](pic/pic16f707.md) | ❌ | ✅ | ❌ | ✅ | ❌ | unitarias | incompleto |
| [PIC16F716](pic/pic16f716.md) | ❌ | ✅ | — | 🟡 | ❌ | — | incompleto |
| [PIC16F720](pic/pic16f720.md) | ❌ | ❌ | ❌ | ✅ | ❌ | unitarias | incompleto |
| [PIC16F721](pic/pic16f721.md) | ❌ | ❌ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F722](pic/pic16f722.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F722A](pic/pic16f722a.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F723](pic/pic16f723.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F723A](pic/pic16f723a.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F724](pic/pic16f724.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F726](pic/pic16f726.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F727](pic/pic16f727.md) | ❌ | ✅ | ❌ | ✅ | ❌ | — | incompleto |
| [PIC16F737](pic/pic16f737.md) | ❌ | ✅ | ✅ | 🟡 | ❌ | xc8, unitarias | incompleto |
| [PIC16F747](pic/pic16f747.md) | ❌ | ✅ | ✅ | 🟡 | ❌ | — | incompleto |
| [PIC16F753](pic/pic16f753.md) | ❌ | ❌ | ❌ | ✅ | ❌ | unitarias | incompleto |
| [PIC16F767](pic/pic16f767.md) | ❌ | ✅ | ✅ | 🟡 | ❌ | — | incompleto |
| [PIC16F777](pic/pic16f777.md) | ❌ | ✅ | ✅ | 🟡 | ❌ | — | incompleto |
| [PIC16F785](pic/pic16f785.md) | ❌ | ❌ | 🟡 | ✅ | ❌ | — | incompleto |

## PIC16F8x

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F83](pic/pic16f83.md) | ❌ | ✅ | — | — | ❌ | — | incompleto |
| [PIC16F84](pic/pic16f84.md) | ❌ | ✅ | — | — | ❌ | — | incompleto |
| [PIC16F84A](pic/pic16f84a.md) | ❌ | ✅ | — | — | ❌ | unitarias | incompleto |
| [PIC16F87](pic/pic16f87.md) | ✅ | ✅ | ✅ | — | ❌ | — | incompleto |
| [PIC16F88](pic/pic16f88.md) | ✅ | ✅ | ✅ | ✅ | ❌ | xc8, unitarias | incompleto |

## PIC16F8xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F818](pic/pic16f818.md) | ❌ | ✅ | ✅ | ✅ | ❌ | xc8, unitarias | incompleto |
| [PIC16F819](pic/pic16f819.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F870](pic/pic16f870.md) | ❌ | ✅ | — | ✅ | ❌ | — | incompleto |
| [PIC16F871](pic/pic16f871.md) | ❌ | ✅ | — | ✅ | ❌ | — | incompleto |
| [PIC16F872](pic/pic16f872.md) | ❌ | ✅ | — | ✅ | ❌ | xc8, unitarias | incompleto |
| [PIC16F873](pic/pic16f873.md) | ❌ | ✅ | — | ✅ | ❌ | — | incompleto |
| [PIC16F873A](pic/pic16f873a.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC16F874](pic/pic16f874.md) | ❌ | ✅ | — | ✅ | ❌ | — | incompleto |
| [PIC16F874A](pic/pic16f874a.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC16F876](pic/pic16f876.md) | ❌ | ✅ | — | ✅ | ❌ | — | incompleto |
| [PIC16F876A](pic/pic16f876a.md) | ✅ | ✅ | — | ✅ | ✅ | xc8, pyxpic, unitarias | verificado |
| [PIC16F877](pic/pic16f877.md) | ❌ | ✅ | — | ✅ | ❌ | unitarias | incompleto |
| [PIC16F877A](pic/pic16f877a.md) | ✅ | ✅ | — | ✅ | ✅ | xc8, unitarias | verificado |
| [PIC16F882](pic/pic16f882.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC16F883](pic/pic16f883.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC16F884](pic/pic16f884.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC16F886](pic/pic16f886.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC16F887](pic/pic16f887.md) | ✅ | ✅ | ✅ | ✅ | ✅ | hardware, xc8, pyxpic, unitarias | verificado |

## PIC16F9xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC16F913](pic/pic16f913.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F914](pic/pic16f914.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F916](pic/pic16f916.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F917](pic/pic16f917.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |
| [PIC16F946](pic/pic16f946.md) | ❌ | ✅ | ✅ | ✅ | ❌ | — | incompleto |

## PIC18F1xxx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F1220](pic/pic18f1220.md) | ✅ | ✅ | ✅ | ✅ | ✅ | xc8, unitarias | verificado |
| [PIC18F1230](pic/pic18f1230.md) | ✅ | ✅ | ✅ | ✅ | ✅ | unitarias | verificado |
| [PIC18F1320](pic/pic18f1320.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F1330](pic/pic18f1330.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |

## PIC18F2xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F242](pic/pic18f242.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F248](pic/pic18f248.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F252](pic/pic18f252.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F258](pic/pic18f258.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |

## PIC18F2xxx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F2220](pic/pic18f2220.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2221](pic/pic18f2221.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2320](pic/pic18f2320.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2321](pic/pic18f2321.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2331](pic/pic18f2331.md) | ✅ | ✅ | ✅ | ❌ | ✅ | — | incompleto |
| [PIC18F2410](pic/pic18f2410.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2420](pic/pic18f2420.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2423](pic/pic18f2423.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2431](pic/pic18f2431.md) | ✅ | ✅ | ✅ | ❌ | ✅ | — | incompleto |
| [PIC18F2439](pic/pic18f2439.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F2450](pic/pic18f2450.md) | ✅ | ✅ | ❌ | ✅ | ✅ | — | incompleto |
| [PIC18F2455](pic/pic18f2455.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2458](pic/pic18f2458.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2480](pic/pic18f2480.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2510](pic/pic18f2510.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2515](pic/pic18f2515.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2520](pic/pic18f2520.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2523](pic/pic18f2523.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2525](pic/pic18f2525.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2539](pic/pic18f2539.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F2550](pic/pic18f2550.md) | ✅ | ✅ | ✅ | ✅ | ✅ | xc8 | verificado |
| [PIC18F2553](pic/pic18f2553.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2580](pic/pic18f2580.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2585](pic/pic18f2585.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2610](pic/pic18f2610.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2620](pic/pic18f2620.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2680](pic/pic18f2680.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2682](pic/pic18f2682.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F2685](pic/pic18f2685.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |

## PIC18F4xx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F442](pic/pic18f442.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F448](pic/pic18f448.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F452](pic/pic18f452.md) | ✅ | ✅ | — | ✅ | ✅ | xc8, unitarias | verificado |
| [PIC18F458](pic/pic18f458.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |

## PIC18F4xxx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F4220](pic/pic18f4220.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4221](pic/pic18f4221.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4320](pic/pic18f4320.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4321](pic/pic18f4321.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4331](pic/pic18f4331.md) | ✅ | ✅ | ✅ | ❌ | ✅ | — | incompleto |
| [PIC18F4410](pic/pic18f4410.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4420](pic/pic18f4420.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4423](pic/pic18f4423.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4431](pic/pic18f4431.md) | ✅ | ✅ | ✅ | ❌ | ✅ | — | incompleto |
| [PIC18F4439](pic/pic18f4439.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F4450](pic/pic18f4450.md) | ✅ | ✅ | ❌ | ✅ | ✅ | — | incompleto |
| [PIC18F4455](pic/pic18f4455.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4458](pic/pic18f4458.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4480](pic/pic18f4480.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4510](pic/pic18f4510.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4515](pic/pic18f4515.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4520](pic/pic18f4520.md) | ✅ | ✅ | ✅ | ✅ | ✅ | xc8 | verificado |
| [PIC18F4523](pic/pic18f4523.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4525](pic/pic18f4525.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4539](pic/pic18f4539.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F4550](pic/pic18f4550.md) | ✅ | ✅ | ✅ | ✅ | ✅ | xc8, unitarias | verificado |
| [PIC18F4553](pic/pic18f4553.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4580](pic/pic18f4580.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4585](pic/pic18f4585.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4610](pic/pic18f4610.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4620](pic/pic18f4620.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4680](pic/pic18f4680.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4682](pic/pic18f4682.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F4685](pic/pic18f4685.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |

## PIC18F6xxx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F6310](pic/pic18f6310.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6390](pic/pic18f6390.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6393](pic/pic18f6393.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6410](pic/pic18f6410.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6490](pic/pic18f6490.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6493](pic/pic18f6493.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6520](pic/pic18f6520.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6525](pic/pic18f6525.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6527](pic/pic18f6527.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6585](pic/pic18f6585.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6620](pic/pic18f6620.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6621](pic/pic18f6621.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6622](pic/pic18f6622.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6627](pic/pic18f6627.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6628](pic/pic18f6628.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6680](pic/pic18f6680.md) | ✅ | ✅ | — | ✅ | ✅ | unitarias | verificado |
| [PIC18F6720](pic/pic18f6720.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F6722](pic/pic18f6722.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F6723](pic/pic18f6723.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |

## PIC18F8xxx

| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |
|---|---|---|---|---|---|---|---|
| [PIC18F8310](pic/pic18f8310.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8390](pic/pic18f8390.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8393](pic/pic18f8393.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8410](pic/pic18f8410.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8490](pic/pic18f8490.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8493](pic/pic18f8493.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8520](pic/pic18f8520.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8525](pic/pic18f8525.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8527](pic/pic18f8527.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8585](pic/pic18f8585.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8620](pic/pic18f8620.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8621](pic/pic18f8621.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8622](pic/pic18f8622.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8627](pic/pic18f8627.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8628](pic/pic18f8628.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
| [PIC18F8680](pic/pic18f8680.md) | ✅ | ✅ | — | ✅ | ✅ | — | verificado |
| [PIC18F8720](pic/pic18f8720.md) | ✅ | ✅ | — | ✅ | ✅ | unitarias | verificado |
| [PIC18F8722](pic/pic18f8722.md) | ✅ | ✅ | ✅ | ✅ | ✅ | xc8 | verificado |
| [PIC18F8723](pic/pic18f8723.md) | ✅ | ✅ | ✅ | ✅ | ✅ | — | verificado |
