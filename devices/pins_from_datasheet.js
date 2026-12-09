#!/usr/bin/env node
"use strict";
// Genera devices/<pic>/pins.json con todos los encapsulados (PDIP, SOIC, QFN, TQFP…) de una familia, leyendo la tabla
// "PINOUT I/O DESCRIPTIONS" de su datasheet (pdftotext -layout). El .atpack no trae los encapsulados: su EDC tiene una sola
// lista de patas, y en varios PIC18 ni siquiera es la del DIP (18F1220: 21 patas; 18F4620: 38).
//
//   node devices/pins_from_datasheet.js <dfp extraído> [familia…] [--out devices] [--datasheets docs/datasheets]
//
// - Las patas de E/S (RA0…RE3), MCLR, OSC1/OSC2 y VUSB salen de la tabla; las funciones de cada pata, del EDC.
// - Las de alimentación y NC están partidas en varias líneas en el PDF: van escritas en FAMILIES con su página.
// - Comprueba que cada encapsulado tenga cada número de pata una sola vez y que la columna DIP coincida con el EDC
//   cuando el EDC es un DIP completo. Si algo no cuadra, no escribe nada.
// Los datasheets se bajan con los enlaces del .pdsc (botón Datasheet del Code Configurator) a docs/datasheets/.

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const edc = require("../vscode-pyxpic/mcc/edc");

// 16F627A/628A/648A y 16F87/88: PDIP18, SSOP20 y QFN28 tienen el mismo orden de señales (diagramas de sus datasheets)
const PINS18 = [
  ["RA2", 1, 1, 26], ["RA3", 2, 2, 27], ["RA4", 3, 3, 28], ["RA5/MCLR/VPP", 4, 4, 1], ["RB0", 6, 7, 7], ["RB1", 7, 8, 8], ["RB2", 8, 9, 9],
  ["RB3", 9, 10, 10], ["RB4", 10, 11, 12], ["RB5", 11, 12, 13], ["RB6", 12, 13, 15], ["RB7", 13, 14, 16], ["RA6/OSC2", 15, 17, 20],
  ["RA7/OSC1", 16, 18, 21], ["RA0", 17, 19, 23], ["RA1", 18, 20, 24],
];

// Alimentación de las huellas de 28 y 40/44 patas de los PIC18 ya verificados (18F2420/4520, 18F4550): las familias con
// la misma huella la toman de aquí; la herramienta exige que cada pata quede una sola vez y avisa si un número no aparece
// en la fila VSS/VDD/NC del PDF
const P28 = { VDD: [20], VSS: [8, 19] };
const Q28 = { VDD: [17], VSS: [5, 16] };
const P40 = { VDD: [11, 32], VSS: [12, 31] };
const Q44 = { VDD: [7, 8, 28, 29], VSS: [6, 30, 31], NC: [13] };
const T44 = { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] };
// TQFP64/TQFP80 de las familias 18FXX20, 6525-8621 y 6585-8680 (filas VSS/VDD/AVSS/AVDD de su tabla 1-2)
const X64 = { VSS: [9, 25, 41, 56], VDD: [10, 26, 38, 57], AVSS: [20], AVDD: [19] };
const X80 = { VSS: [11, 31, 51, 70], VDD: [12, 32, 48, 71], AVSS: [26], AVDD: [25] };
const T28 = (title, chips, columns, same) => ({ title, chips, columns, same, checkPower: true, power: Object.fromEntries(columns.map((c) => [c, /QFN/.test(c) ? Q28 : P28])) });
const T40 = (title, chips, columns) => ({ title, chips, columns, checkPower: true, power: Object.fromEntries(columns.map((c) => [c, /QFN/.test(c) ? Q44 : /TQFP/.test(c) ? T44 : P40])) });

// Por familia: el PDF, su número DS, cada tabla (título, columnas → encapsulado, PIC) y las patas de alimentación/NC.
const FAMILIES = {
  "18f4550": {
    pdf: "PIC18F2455-4550.pdf",
    ds: "DS39632E",
    tables: [
      { title: "TABLE 1-2: PIC18F2455/2550 PINOUT", chips: ["PIC18F2455", "PIC18F2550"], columns: ["PDIP28"],
        power: { PDIP28: { VDD: [20], VSS: [8, 19] } } },
      { title: "TABLE 1-3: PIC18F4455/4550 PINOUT", chips: ["PIC18F4455", "PIC18F4550"], columns: ["PDIP40", "QFN44", "TQFP44"],
        power: {
          PDIP40: { VDD: [11, 32], VSS: [12, 31] },
          QFN44: { VDD: [7, 8, 28, 29], VSS: [6, 30, 31], NC: [13] },
          TQFP44: { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] },
        } },
    ],
  },
  "18f4520": {
    pdf: "PIC18F2420-4520.pdf",
    ds: "DS30009631F",
    tables: [
      { title: "TABLE 1-2: PIC18F2420/2520 PINOUT", chips: ["PIC18F2420", "PIC18F2520"], columns: ["SPDIP28", "QFN28"],
        power: { SPDIP28: { VDD: [20], VSS: [8, 19] }, QFN28: { VDD: [17], VSS: [5, 16] } } },
      { title: "TABLE 1-3: PIC18F4420/4520 PINOUT", chips: ["PIC18F4420", "PIC18F4520"], columns: ["PDIP40", "QFN44", "TQFP44"],
        power: {
          PDIP40: { VDD: [11, 32], VSS: [12, 31] },
          QFN44: { VDD: [7, 8, 28, 29], VSS: [6, 30, 31], NC: [13] },
          TQFP44: { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] },
        } },
    ],
  },
  "18f4620": {
    pdf: "PIC18F2525-4620.pdf",
    ds: "DS39626E",
    tables: [
      { title: "TABLE 1-2: PIC18F2525/2620 PINOUT", chips: ["PIC18F2525", "PIC18F2620"], columns: ["SPDIP28"],
        power: { SPDIP28: { VDD: [20], VSS: [8, 19] } } },
      { title: "TABLE 1-3: PIC18F4525/4620 PINOUT", chips: ["PIC18F4525", "PIC18F4620"], columns: ["PDIP40", "QFN44", "TQFP44"],
        power: {
          PDIP40: { VDD: [11, 32], VSS: [12, 31] },
          QFN44: { VDD: [7, 8, 28, 29], VSS: [6, 30, 31], NC: [13] },
          TQFP44: { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] },
        } },
    ],
  },
  "18f452": {
    pdf: "PIC18FXX2.pdf",
    ds: "DS39564C",
    tables: [
      { title: "TABLE 1-2: PIC18F2X2 PINOUT", chips: ["PIC18F242", "PIC18F252"], columns: ["PDIP28", "SOIC28"],
        power: { PDIP28: { VDD: [20], VSS: [8, 19] }, SOIC28: { VDD: [20], VSS: [8, 19] } } },
      // pdftotext desordena esta tabla: las filas van escritas a mano desde la tabla 1-3 y los diagramas de la p.2
      { title: "TABLE 1-3: PIC18F4X2 PINOUT", chips: ["PIC18F442", "PIC18F452"], columns: ["PDIP40", "PLCC44", "TQFP44"],
        rows: [
          ["MCLR/VPP", 1, 2, 18], ["RA0/AN0", 2, 3, 19], ["RA1/AN1", 3, 4, 20], ["RA2/AN2/VREF-", 4, 5, 21], ["RA3/AN3/VREF+", 5, 6, 22],
          ["RA4/T0CKI", 6, 7, 23], ["RA5/AN4/SS/LVDIN", 7, 8, 24], ["RE0/RD/AN5", 8, 9, 25], ["RE1/WR/AN6", 9, 10, 26], ["RE2/CS/AN7", 10, 11, 27],
          ["OSC1/CLKI", 13, 14, 30], ["OSC2/CLKO/RA6", 14, 15, 31], ["RC0/T1OSO/T1CKI", 15, 16, 32], ["RC1/T1OSI/CCP2", 16, 18, 35],
          ["RC2/CCP1", 17, 19, 36], ["RC3/SCK/SCL", 18, 20, 37], ["RD0/PSP0", 19, 21, 38], ["RD1/PSP1", 20, 22, 39], ["RD2/PSP2", 21, 23, 40],
          ["RD3/PSP3", 22, 24, 41], ["RC4/SDI/SDA", 23, 25, 42], ["RC5/SDO", 24, 26, 43], ["RC6/TX/CK", 25, 27, 44], ["RC7/RX/DT", 26, 29, 1],
          ["RD4/PSP4", 27, 30, 2], ["RD5/PSP5", 28, 31, 3], ["RD6/PSP6", 29, 32, 4], ["RD7/PSP7", 30, 33, 5], ["RB0/INT0", 33, 36, 8],
          ["RB1/INT1", 34, 37, 9], ["RB2/INT2", 35, 38, 10], ["RB3/CCP2", 36, 39, 11], ["RB4", 37, 41, 14], ["RB5/PGM", 38, 42, 15],
          ["RB6/PGC", 39, 43, 16], ["RB7/PGD", 40, 44, 17],
        ],
        power: {
          PDIP40: { VDD: [11, 32], VSS: [12, 31] },
          PLCC44: { VDD: [12, 35], VSS: [13, 34], NC: [1, 17, 28, 40] },
          TQFP44: { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] },
        } },
    ],
  },
  // PIC16 (sus PDF están en docs/, no en docs/datasheets/)
  "16f877a": {
    pdf: "../16F87XA.pdf",
    ds: "DS39582C",
    tables: [
      // la columna "PDIP, SOIC" vale para los dos: el SOIC28 sale con la misma numeración
      { title: "TABLE 1-2: PIC16F873A/876A PINOUT", chips: ["PIC16F873A", "PIC16F876A"], columns: ["PDIP28", "QFN28"], same: { SOIC28: "PDIP28", SSOP28: "PDIP28" }, add: [["RB7/PGD", 28, 25]],
        // la tabla dice VSS "5, 6" en QFN, pero la 6 es OSC1: el diagrama de la p.2 da VSS en 5 y 16 (errata de la tabla)
        power: { PDIP28: { VDD: [20], VSS: [8, 19] }, QFN28: { VDD: [17], VSS: [5, 16] } } },
      // pdftotext desordena esta tabla: filas a mano desde la tabla 1-3 y los diagramas (mismas patas que el 18F452 en
      // PDIP/PLCC/TQFP); la herramienta avisa de cada diferencia con lo que lee
      { title: "TABLE 1-3: PIC16F874A/877A PINOUT", chips: ["PIC16F874A", "PIC16F877A"], columns: ["PDIP40", "PLCC44", "TQFP44", "QFN44"],
        rows: [
          ["MCLR/VPP", 1, 2, 18, 18], ["RA0/AN0", 2, 3, 19, 19], ["RA1/AN1", 3, 4, 20, 20], ["RA2/AN2/VREF-/CVREF", 4, 5, 21, 21], ["RA3/AN3/VREF+", 5, 6, 22, 22],
          ["RA4/T0CKI/C1OUT", 6, 7, 23, 23], ["RA5/AN4/SS/C2OUT", 7, 8, 24, 24], ["RE0/RD/AN5", 8, 9, 25, 25], ["RE1/WR/AN6", 9, 10, 26, 26], ["RE2/CS/AN7", 10, 11, 27, 27],
          ["OSC1/CLKI", 13, 14, 30, 32], ["OSC2/CLKO", 14, 15, 31, 33], ["RC0/T1OSO/T1CKI", 15, 16, 32, 34], ["RC1/T1OSI/CCP2", 16, 18, 35, 35],
          ["RC2/CCP1", 17, 19, 36, 36], ["RC3/SCK/SCL", 18, 20, 37, 37], ["RD0/PSP0", 19, 21, 38, 38], ["RD1/PSP1", 20, 22, 39, 39], ["RD2/PSP2", 21, 23, 40, 40],
          ["RD3/PSP3", 22, 24, 41, 41], ["RC4/SDI/SDA", 23, 25, 42, 42], ["RC5/SDO", 24, 26, 43, 43], ["RC6/TX/CK", 25, 27, 44, 44], ["RC7/RX/DT", 26, 29, 1, 1],
          ["RD4/PSP4", 27, 30, 2, 2], ["RD5/PSP5", 28, 31, 3, 3], ["RD6/PSP6", 29, 32, 4, 4], ["RD7/PSP7", 30, 33, 5, 5], ["RB0/INT", 33, 36, 8, 9],
          ["RB1", 34, 37, 9, 10], ["RB2", 35, 38, 10, 11], ["RB3/PGM", 36, 39, 11, 12], ["RB4", 37, 41, 14, 14], ["RB5", 38, 42, 15, 15],
          ["RB6/PGC", 39, 43, 16, 16], ["RB7/PGD", 40, 44, 17, 17],
        ],
        power: {
          PDIP40: { VDD: [11, 32], VSS: [12, 31] },
          PLCC44: { VDD: [12, 35], VSS: [13, 34], NC: [1, 17, 28, 40] },
          TQFP44: { VDD: [7, 28], VSS: [6, 29], NC: [12, 13, 33, 34] },
          QFN44: { VDD: [7, 8, 28, 29], VSS: [6, 30, 31], NC: [13] },
        } },
    ],
  },
  "16f887": {
    pdf: "../PIC16F887_datasheet.pdf",
    ds: "DS40001291H",
    tables: [
      { title: "TABLE 1: 28-PIN PDIP, SOIC, SSOP ALLOCATION TABLE", allocation: true, chips: ["PIC16F882", "PIC16F883", "PIC16F886"], columns: ["PDIP28"], same: { SOIC28: "PDIP28", SSOP28: "PDIP28" } },
      { title: "TABLE 2: 28-PIN QFN ALLOCATION TABLE", allocation: true, chips: ["PIC16F882", "PIC16F883", "PIC16F886"], columns: ["QFN28"] },
      { title: "TABLE 3: 40-PIN PDIP ALLOCATION TABLE", allocation: true, chips: ["PIC16F884", "PIC16F887"], columns: ["PDIP40"] },
      { title: "TABLE 4: 44-PIN QFN ALLOCATION TABLE", allocation: true, chips: ["PIC16F884", "PIC16F887"], columns: ["QFN44"] },
      { title: "TABLE 5: 44-PIN TQFP ALLOCATION TABLE", allocation: true, chips: ["PIC16F884", "PIC16F887"], columns: ["TQFP44"] },
    ],
  },
  // 18 patas: la tabla 3-2 del 16F628A no trae números; las filas salen de los diagramas de la p.4 (DS40044G) y de las
  // p.2-3 (DS30487D), leídos a 220 ppp; la herramienta las compara con la tabla 1-2 del 16F88 donde se puede leer
  "16f628a": {
    pdf: "pic16/16F627A-16F648A.pdf",
    ds: "DS40044G",
    tables: [
      { title: "TABLE 3-2: PIC16F627A/628A/648A PINOUT", cite: "DS40044G Pin Diagrams, p.4", chips: ["PIC16F627A", "PIC16F628A", "PIC16F648A"], columns: ["PDIP18", "SSOP20", "QFN28"], same: { SOIC18: "PDIP18" },
        rows: PINS18,
        power: { PDIP18: { VDD: [14], VSS: [5] }, SSOP20: { VDD: [15, 16], VSS: [5, 6] }, QFN28: { VDD: [17, 19], VSS: [3, 5], NC: [2, 4, 6, 11, 14, 18, 22, 25] } } },
    ],
  },
  "16f88": {
    pdf: "pic16/16F87-16F88.pdf",
    ds: "DS30487D",
    tables: [
      { title: "TABLE 1-2: PIC16F87/88 PINOUT", cite: "DS30487D Pin Diagrams, p.2-3", chips: ["PIC16F87", "PIC16F88"], columns: ["PDIP18", "SSOP20", "QFN28"], same: { SOIC18: "PDIP18" },
        rows: PINS18,
        power: { PDIP18: { VDD: [14], VSS: [5] }, SSOP20: { VDD: [15, 16], VSS: [5, 6] }, QFN28: { VDD: [17, 19], VSS: [3, 5], NC: [2, 4, 6, 11, 14, 18, 22, 25] } } },
    ],
  },
  // fase F: el resto de familias PIC18 de 28 y 40/44 patas
  "18f4320": { pdf: "PIC18F2220-4320.pdf", ds: "DS39599G", tables: [
    // pdftotext junta las dos columnas iguales ("1 1" sale "11"): esas filas van escritas (coinciden con el PDIP del EDC)
    { ...T28("TABLE 1-2: PIC18F2220/2320 PINOUT", ["PIC18F2220", "PIC18F2320"], ["PDIP28", "SOIC28"]),
      add: [["MCLR/VPP", 1, 1], ["OSC1/CLKI/RA7", 9, 9], ["RA0", 2, 2], ["RA1", 3, 3], ["RA2", 4, 4], ["RA3", 5, 5], ["RA4", 6, 6]] },
    // QFN44 con NC en 13 y 28 y VDD en 29 (huella propia); la fila NC de la tabla omite las del TQFP: diagramas de la p.5
    { ...T40("TABLE 1-3: PIC18F4220/4320 PINOUT", ["PIC18F4220", "PIC18F4320"], ["PDIP40", "TQFP44", "QFN44"]), cite: "DS39599G tabla 1-3 y diagramas de la p.5",
      power: { PDIP40: P40, TQFP44: T44, QFN44: { VDD: [7, 8, 29], VSS: [6, 30, 31], NC: [13, 28] } }, checkPower: false },
  ] },
  "18f4321": { pdf: "PIC18F2221-4321.pdf", ds: "DS39689F", tables: [
    T28("TABLE 1-2: PIC18F2221/2321 PINOUT", ["PIC18F2221", "PIC18F2321"], ["SPDIP28", "QFN28"], { SOIC28: "SPDIP28" }),
    T40("TABLE 1-3: PIC18F4221/4321 PINOUT", ["PIC18F4221", "PIC18F4321"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4610": { pdf: "PIC18F2X1X-4X1X.pdf", ds: "DS39636D", tables: [
    T28("TABLE 1-3: PIC18F2410/2415/2510/2515/2610 PINOUT", ["PIC18F2410", "PIC18F2510", "PIC18F2515", "PIC18F2610"], ["SPDIP28", "QFN28"], { SOIC28: "SPDIP28" }),
    T40("TABLE 1-4: PIC18F4410/4415/4510/4515/4610 PINOUT", ["PIC18F4410", "PIC18F4510", "PIC18F4515", "PIC18F4610"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4523": { pdf: "PIC18F2423-4523.pdf", ds: "DS39755C", tables: [
    T28("TABLE 1-2: PIC18F2423/2523 PINOUT", ["PIC18F2423", "PIC18F2523"], ["PDIP28", "QFN28"]),
    T40("TABLE 1-3: PIC18F4423/4523 PINOUT", ["PIC18F4423", "PIC18F4523"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4450": { pdf: "PIC18F2450-4450.pdf", ds: "DS39760D", tables: [
    T28("TABLE 1-2: PIC18F2450 PINOUT", ["PIC18F2450"], ["SPDIP28", "QFN28"], { SOIC28: "SPDIP28" }),
    T40("TABLE 1-3: PIC18F4450 PINOUT", ["PIC18F4450"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4553": { pdf: "PIC18F2458-4553.pdf", ds: "DS39887C", tables: [
    T28("TABLE 1-2: PIC18F2458/2553 PINOUT", ["PIC18F2458", "PIC18F2553"], ["SPDIP28"], { SOIC28: "SPDIP28" }),
    T40("TABLE 1-3: PIC18F4458/4553 PINOUT", ["PIC18F4458", "PIC18F4553"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4580": { pdf: "PIC18F2480-4580.pdf", ds: "DS39637D", tables: [
    // filas ilegibles en la tabla: escritas desde el diagrama de la p.4 (28-Pin SPDIP y 28-Pin QFN)
    { ...T28("TABLE 1-2: PIC18F2480/2580 PINOUT", ["PIC18F2480", "PIC18F2580"], ["SPDIP28", "QFN28"], { SOIC28: "SPDIP28" }), cite: "DS39637D tabla 1-2 y diagrama de la p.4",
      add: [["RA1", 3, 28], ["RA2", 4, 1], ["RA3", 5, 2], ["RA4", 6, 3], ["RA5", 7, 4], ["RB0", 21, 18]] },
    T40("TABLE 1-3: PIC18F4480/4580 PINOUT", ["PIC18F4480", "PIC18F4580"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4680": { pdf: "PIC18F2585-4680.pdf", ds: "DS30009625D", tables: [
    T28("TABLE 1-2: PIC18F2585/2680 PINOUT", ["PIC18F2585", "PIC18F2680"], ["PDIP28"], { SOIC28: "PDIP28" }),
    T40("TABLE 1-3: PIC18F4585/4680 PINOUT", ["PIC18F4585", "PIC18F4680"], ["PDIP40", "QFN44", "TQFP44"]),
  ] },
  "18f4685": { pdf: "PIC18F2682-4685.pdf", ds: "DS39761C", tables: [
    T28("TABLE 1-2: PIC18F2682/2685 PINOUT", ["PIC18F2682", "PIC18F2685"], ["PDIP28"], { SOIC28: "PDIP28" }),
    // OSC1/OSC2 sin números legibles y AVDD/AVSS del QFN44: del diagrama de la p.5
    { ...T40("TABLE 1-3: PIC18F4682/4685 PINOUT", ["PIC18F4682", "PIC18F4685"], ["PDIP40", "QFN44", "TQFP44"]), cite: "DS39761C tabla 1-3 y diagramas de la p.5",
      power: { PDIP40: P40, QFN44: { VDD: [8, 29], AVDD: [7, 28], VSS: [6, 31], AVSS: [30], NC: [13] }, TQFP44: T44 }, checkPower: false,
      add: [["OSC1/CLKI/RA7", 13, 32, 30], ["OSC2/CLKO/RA6", 14, 33, 31]] },
  ] },
  "18f4431": { pdf: "PIC18F2331-4431.pdf", ds: "DS39616D", tables: [
    // VDD en 7 y 20, VSS en 8 y 19 (QFN: 4/17 y 5/16), según su tabla; OSC1/RA7 9/6 (números en la línea siguiente)
    { ...T28("TABLE 1-2: PIC18F2331/2431 PINOUT", ["PIC18F2331", "PIC18F2431"], ["SPDIP28", "QFN28"], { SOIC28: "SPDIP28" }),
      power: { SPDIP28: { VDD: [7, 20], VSS: [8, 19] }, QFN28: { VDD: [4, 17], VSS: [5, 16] } }, add: [["OSC1/CLKI/RA7", 9, 6]] },
    T40("TABLE 1-3: PIC18F4331/4431 PINOUT", ["PIC18F4331", "PIC18F4431"], ["PDIP40", "TQFP44", "QFN44"]),
  ] },
  "18f4539": { pdf: "PIC18FXX39.pdf", ds: "DS30485B", tables: [
    T28("TABLE 1-2: PIC18F2X39 PINOUT", ["PIC18F2439", "PIC18F2539"], ["PDIP28", "SOIC28"]),
    // filas ilegibles y alimentación: del diagrama de la p.2 (huella propia: PWM1/PWM2 en 35/36, AVDD 8 y AVSS 30 en QFN)
    { ...T40("TABLE 1-3: PIC18F4X39 PINOUT", ["PIC18F4439", "PIC18F4539"], ["PDIP40", "QFN44", "TQFP44"]), cite: "DS30485B tabla 1-3 y diagramas de la p.2",
      power: { PDIP40: P40, QFN44: { VDD: [7, 28, 29], AVDD: [8], VSS: [6, 31], AVSS: [30], NC: [13] }, TQFP44: T44 }, checkPower: false,
      add: [["RC3", 18, 37, 37], ["RB1", 34, 10, 9], ["RB2", 35, 11, 10], ["RB3", 36, 12, 11], ["RB4", 37, 14, 14], ["RB5", 38, 15, 15], ["RB6", 39, 16, 16]] },
  ] },
  // 64 y 80 patas: una tabla por encapsulado (una columna), la alimentación se lee de su fila en el PDF
  "18f8410": { pdf: "PIC18F6310-8410.pdf", ds: "DS39635C", tables: [
    { title: "TABLE 1-2: PIC18F6310/6410 PINOUT", chips: ["PIC18F6310", "PIC18F6410"], columns: ["TQFP64"], autoPower: true },
    { title: "TABLE 1-3: PIC18F8310/8410 PINOUT", chips: ["PIC18F8310", "PIC18F8410"], columns: ["TQFP80"], autoPower: true },
  ] },
  "18f8490": { pdf: "PIC18F6390-8490.pdf", ds: "DS39629C", tables: [
    { title: "TABLE 1-2: PIC18F6X90 PINOUT", chips: ["PIC18F6390", "PIC18F6490"], columns: ["TQFP64"], autoPower: true },
    { title: "TABLE 1-3: PIC18F8X90 PINOUT", chips: ["PIC18F8390", "PIC18F8490"], columns: ["TQFP80"], autoPower: true },
  ] },
  "18f8493": { pdf: "PIC18F6393-8493.pdf", ds: "DS39896C", tables: [
    { title: "TABLE 1-2: PIC18F6X93 PINOUT", chips: ["PIC18F6393", "PIC18F6493"], columns: ["TQFP64"], autoPower: true },
    { title: "TABLE 1-3: PIC18F8X93 PINOUT", chips: ["PIC18F8393", "PIC18F8493"], columns: ["TQFP80"], autoPower: true },
  ] },
  "18f8722": { pdf: "PIC18F8722-familia.pdf", ds: "DS39646C", tables: [
    { title: "TABLE 1-3: PIC18F6527/6622/6627/6722 PINOUT", chips: ["PIC18F6527", "PIC18F6622", "PIC18F6627", "PIC18F6722"], columns: ["TQFP64"], autoPower: true },
    { title: "TABLE 1-4: PIC18F8527/8622/8627/8722 PINOUT", chips: ["PIC18F8527", "PIC18F8622", "PIC18F8627", "PIC18F8722"], columns: ["TQFP80"], autoPower: true },
  ] },
  // 248/258 en SPDIP28 (y SOIC28, misma columna); 448/458 en PDIP40, TQFP44 y PLCC44. Con -layout los números se
  // corren de fila (RA4 sale en la 5): filas escritas a mano en el orden de -raw de la tabla 1-2
  "18f458": { pdf: "PIC18F248-458.pdf", ds: "DS41159E", tables: [
    { title: "TABLE 1-2: PIC18FXX8 PINOUT", columns: ["SPDIP28", "PDIP40", "TQFP44", "PLCC44"], checkPower: true, same: { SOIC28: "SPDIP28" },
      rows: [
        ["MCLR/VPP", 1, 1, 18, 2], ["OSC1/CLKI", 9, 13, 30, 14], ["OSC2/CLKO/RA6", 10, 14, 31, 15], ["RA0/AN0/CVREF", 2, 2, 19, 3],
        ["RA1/AN1", 3, 3, 20, 4], ["RA2/AN2/VREF-", 4, 4, 21, 5], ["RA3/AN3/VREF+", 5, 5, 22, 6], ["RA4/T0CKI", 6, 6, 23, 7],
        ["RA5/AN4/SS/LVDIN", 7, 7, 24, 8], ["RB0/INT0", 21, 33, 8, 36], ["RB1/INT1", 22, 34, 9, 37], ["RB2/CANTX/INT2", 23, 35, 10, 38],
        ["RB3/CANRX", 24, 36, 11, 39], ["RB4", 25, 37, 14, 41], ["RB5/PGM", 26, 38, 15, 42], ["RB6/PGC", 27, 39, 16, 43],
        ["RB7/PGD", 28, 40, 17, 44], ["RC0/T1OSO/T1CKI", 11, 15, 32, 16], ["RC1/T1OSI", 12, 16, 35, 18], ["RC2/CCP1", 13, 17, 36, 19],
        ["RC3/SCK/SCL", 14, 18, 37, 20], ["RC4/SDI/SDA", 15, 23, 42, 25], ["RC5/SDO", 16, 24, 43, 26], ["RC6/TX/CK", 17, 25, 44, 27],
        ["RC7/RX/DT", 18, 26, 1, 29], ["RD0/PSP0/C1IN+", null, 19, 38, 21], ["RD1/PSP1/C1IN-", null, 20, 39, 22],
        ["RD2/PSP2/C2IN+", null, 21, 40, 23], ["RD3/PSP3/C2IN-", null, 22, 41, 24], ["RD4/PSP4/ECCP1/P1A", null, 27, 2, 30],
        ["RD5/PSP5/P1B", null, 28, 3, 31], ["RD6/PSP6/P1C", null, 29, 4, 32], ["RD7/PSP7/P1D", null, 30, 5, 33],
        ["RE0/AN5/RD", null, 8, 25, 9], ["RE1/AN6/WR/C1OUT", null, 9, 26, 10], ["RE2/AN7/CS/C2OUT", null, 10, 27, 11],
      ],
      power: { SPDIP28: P28, PDIP40: P40, TQFP44: T44, PLCC44: { VDD: [12, 35], VSS: [13, 34], NC: [1, 17, 28, 40] } },
      groups: [{ chips: ["PIC18F248", "PIC18F258"], columns: [0] }, { chips: ["PIC18F448", "PIC18F458"], columns: [1, 2, 3] }] },
  ] },
  "18f8723": { pdf: "PIC18F8723-familia.pdf", ds: "DS39894B", tables: [
    { title: "TABLE 1-2: PIC18F6628/6723 (64-PIN) PINOUT", chips: ["PIC18F6628", "PIC18F6723"], columns: ["TQFP64"], autoPower: true },
    { title: "TABLE 1-3: PIC18F8628/8723 (80-PIN) PINOUT", chips: ["PIC18F8628", "PIC18F8723"], columns: ["TQFP80"], autoPower: true },
  ] },
  // 64 y 80 patas en una misma tabla: grupos de PIC por columna. Las filas VSS/VDD mezclan los números de todas las
  // columnas, así que la alimentación de cada encapsulado va escrita aquí (de la tabla 1-2) y se comprueba contra su fila
  "18f8720": { pdf: "PIC18F6520-8720.pdf", ds: "DS39609C", tables: [
    { title: "TABLE 1-2: PIC18FXX20 PINOUT", columns: ["TQFP64", "TQFP80"], checkPower: true, power: { TQFP64: X64, TQFP80: X80 },
      groups: [{ chips: ["PIC18F6520", "PIC18F6620", "PIC18F6720"], columns: [0] }, { chips: ["PIC18F8520", "PIC18F8620", "PIC18F8720"], columns: [1] }] },
  ] },
  "18f8621": { pdf: "PIC18F6525-8621.pdf", ds: "DS39612C", tables: [
    { title: "TABLE 1-2: PIC18F6525/6621/8525/8621 PINOUT", columns: ["TQFP64", "TQFP80"], checkPower: true, power: { TQFP64: X64, TQFP80: X80 },
      groups: [{ chips: ["PIC18F6525", "PIC18F6621"], columns: [0] }, { chips: ["PIC18F8525", "PIC18F8621"], columns: [1] }] },
  ] },
  "18f8680": { pdf: "PIC18F6585-8680.pdf", ds: "DS30491D", tables: [
    { title: "TABLE 1-2: PIC18F6585/8585/6680/8680 PINOUT", columns: ["TQFP64", "PLCC68", "TQFP80"], checkPower: true,
      power: { TQFP64: X64, PLCC68: { VSS: [19, 36, 53, 68], VDD: [2, 20, 37, 49], AVSS: [30], AVDD: [29], NC: [1, 18, 35, 52] }, TQFP80: X80 },
      groups: [{ chips: ["PIC18F6585", "PIC18F6680"], columns: [0, 1] }, { chips: ["PIC18F8585", "PIC18F8680"], columns: [2] }] },
  ] },
  "18f1330": { pdf: "PIC18F1230-1330.pdf", ds: "DS39758D", tables: [
    // alimentación comprobada en los diagramas de las p.4 y 5
    { title: "TABLE 1-2: PIC18F1230/1330 PINOUT", cite: "DS39758D tabla 1-2 y diagramas de las p.4-5", chips: ["PIC18F1230", "PIC18F1330"], columns: ["PDIP18", "SSOP20", "QFN28"], same: { SOIC18: "PDIP18" },
      power: { PDIP18: { VDD: [14], VSS: [5] }, SSOP20: { AVDD: [15], VDD: [16], VSS: [5], AVSS: [6] }, QFN28: { AVDD: [17], VDD: [19], VSS: [3], AVSS: [5], NC: [2, 4, 6, 11, 14, 18, 22, 25] } } },
  ] },
  "18f1320": {
    pdf: "PIC18F1220-1320.pdf",
    ds: "DS30009605G",
    tables: [
      // pdftotext separa los números de PORTA de sus nombres: filas escritas a mano desde la tabla 1-2 y los diagramas de la p.2
      { title: "TABLE 1-2: PIC18F1220/1320 PINOUT", chips: ["PIC18F1220", "PIC18F1320"], columns: ["PDIP18", "SSOP20", "QFN28"],
        rows: [
          ["RA0/AN0", 1, 1, 26], ["RA1/AN1/LVDIN", 2, 2, 27], ["RA4/T0CKI", 3, 3, 28], ["MCLR/VPP/RA5", 4, 4, 1], ["RA2/AN2/VREF-", 6, 7, 7],
          ["RA3/AN3/VREF+", 7, 8, 8], ["RB0/AN4/INT0", 8, 9, 9], ["RB1/AN5/TX/CK/INT1", 9, 10, 10], ["RB4/AN6/RX/DT/KBI0", 10, 11, 12],
          ["RB5/PGM/KBI1", 11, 12, 13], ["RB6/PGC/T1OSO/T13CKI/P1C/KBI2", 12, 13, 15], ["RB7/PGD/T1OSI/P1D/KBI3", 13, 14, 16],
          ["OSC2/CLKO/RA6", 15, 17, 20], ["OSC1/CLKI/RA7", 16, 18, 21], ["RB2/P1B/INT2", 17, 19, 23], ["RB3/CCP1/P1A", 18, 20, 24],
        ],
        // en el PDIP la misma pata es VSS y AVSS (VDD y AVDD); en SSOP y QFN van separadas
        power: { PDIP18: { VDD: [14], VSS: [5] }, SSOP20: { AVDD: [15], VDD: [16], VSS: [5], AVSS: [6] }, QFN28: { AVDD: [17], VDD: [19], VSS: [3], AVSS: [5], NC: [2, 4, 6, 11, 14, 18, 22, 25] } } },
    ],
  },
};

const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 ? args.splice(i, 2)[1] : def;
};
const out = opt("--out", path.join(__dirname));
const dsDir = opt("--datasheets", path.join(__dirname, "..", "docs", "datasheets"));
const [dfp, ...wanted] = args;
if (!dfp) {
  console.error("uso: node devices/pins_from_datasheet.js <dfp extraído> [familia…] [--out devices] [--datasheets docs/datasheets]");
  console.error(`familias: ${Object.keys(FAMILIES).join(", ")}`);
  process.exit(2);
}

const PORT = /^R[A-K]\d$/;
const NUM = /^(\d+|-+)$/;

/** Texto del PDF con pdftotext -layout; las páginas quedan separadas por \f. */
function pdfText(pdf) {
  return execFileSync("pdftotext", ["-layout", pdf, "-"], { maxBuffer: 64 * 1024 * 1024 }).toString("utf8");
}

/** Las filas de la tabla: nombre (RA0/AN0…) y el primer número de cada columna. */
function tableRows(text, title, ncols) {
  const lines = text.split(/\r?\n/);
  const rows = [];
  const power = {};
  let page;
  let inside = false;
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (l.startsWith("TABLE")) {
      inside = l.replace(/\s+/g, " ").startsWith(title);
      if (inside && !page) page = /-page\s+(\d+)/.exec(lines.slice(i, i + 120).join("\n"))?.[1];
      continue;
    }
    if (!inside || /^(Legend|Note|DS\d)/.test(l)) continue;
    // fila: el nombre en la columna 0 y, detrás, los números (o "--") de cada encapsulado; a veces el número está en la
    // línea de una función (ICPGC -- -- 12), pero esas filas son NC y van escritas a mano
    const m = /^([A-Z][A-Z0-9/+-]*?)(?:\(\d\))?\s+(.*)$/.exec(l);
    if (!m) continue;
    // alimentación: "VSS 9, 25, 41, 56" y su continuación en las líneas siguientes (solo números y comas)
    const pw = /^(VSS|VDD|AVDD|AVSS|NC)$/.exec(m[1].replace(/\/$/, ""));
    if (pw) {
      const list = (power[pw[1]] ||= []);
      const take = (s) => {
        for (const t of s.split(/\s+/)) {
          const x = t.replace(/,$/, "");
          if (/^\d+$/.test(x)) list.push(Number(x));
          else if (x && !/^-+$/.test(x)) return false;
        }
        return true;
      };
      take(m[2].trim().replace(/\s+P\s.*$|\s+--.*$/, ""));
      // la continuación puede venir tras una línea en blanco ("VDD 11, 32 7, 8, 7, 28" … "28, 29")
      for (let j = i + 1; j < lines.length && j < i + 6; j++) {
        if (!lines[j].trim()) continue;
        if (!/^\s*[\d,\s]+$/.test(lines[j])) break;
        take(lines[j].trim());
      }
      continue;
    }
    const tokens = m[2].trim().split(/\s+/);
    const nums = [];
    for (const t of tokens) {
      if (!NUM.test(t)) break;
      nums.push(t);
    }
    if (nums.length < ncols) continue;
    rows.push({ name: m[1].replace(/\/$/, ""), nums: nums.slice(0, ncols).map((n) => (/^\d+$/.test(n) ? Number(n) : null)) });
  }
  return { rows, page, power };
}

/**
 * Tablas de asignación (16F88x: "TABLE 4: 44-PIN QFN ALLOCATION TABLE"), leídas con pdftotext -raw: una fila por pata,
 * "RA0 19 AN0/ULPWU …" o "-- 7 … VDD" para alimentación y NC.
 */
function allocationRows(raw, title) {
  const lines = raw.split(/\r?\n/);
  const start = lines.findIndex((l) => l.replace(/\s+/g, " ").startsWith(title));
  if (start < 0) return { rows: [] };
  const rows = [];
  const power = {};
  for (const l of lines.slice(start + 1)) {
    if (/^(TABLE|Note)/.test(l)) break;
    const io = /^(R[A-E]\d)\s+(\d+)\s/.exec(l);
    if (io) {
      rows.push({ name: io[1], nums: [Number(io[2])] });
      continue;
    }
    const pw = /^--\s+(\d+)\s.*\b(VDD|VSS|NC)\b/.exec(l);
    if (pw) (power[pw[2]] ||= []).push(Number(pw[1]));
  }
  const page = /-page\s+(\d+)/.exec(lines.slice(start, start + 120).join("\n"))?.[1];
  return { rows, power, page };
}

/**
 * Los números de las filas VSS/VDD/NC/AVDD/AVSS de una tabla (pdftotext -raw): la fila y sus líneas de continuación que
 * solo traen números y comas ("31", "28, 29", "12,13,").
 */
function powerTokens(raw, title) {
  // "AVSS" sola y su nota en la línea siguiente ("(6) 20 26 P -- …", 18FXX20): se juntan en una fila
  const lines = raw.split(/\r?\n/).reduce((acc, l) => {
    if (/^\(\d\)\s/.test(l) && /^(AVSS|AVDD|VSS|VDD)$/.test(acc[acc.length - 1] || "")) acc[acc.length - 1] += l;
    else acc.push(l);
    return acc;
  }, []);
  const out = {};
  let inside = false;
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (/^TABLE/.test(l)) inside = l.replace(/\s+/g, " ").startsWith(title);
    if (!inside) continue;
    // filas NC/ICCK, NC/ICDT, NC/ICRST, NC/ICPORTS de los PIC18 USB: -raw deja su número solo en una línea "-- -- 12"
    const icd = /^--\s+--\s+(\d+)(\s|$)/.exec(l);
    if (icd) (out.NC ||= []).push(Number(icd[1]));
    const m = /^(VSS|VDD|NC|AVDD|AVSS)(?:\/[A-Z0-9/]+)?(?:\(\d\))?\s+(.*)$/.exec(l);
    if (!m) continue;
    const list = (out[m[1]] ||= []);
    const take = (s) => {
      for (const t of s.split(/[\s,]+/)) {
        if (/^\d+$/.test(t)) list.push(Number(t));
        else if (t && !/^-+$/.test(t)) return false;
      }
      return true;
    };
    take(m[2].replace(/\s(P|I|O)\s.*$/, ""));
    // continuación: líneas que empiezan con números ("31", "28, 29", "6, 29 P -- Ground…": se toma hasta el texto)
    for (let j = i + 1; j < lines.length && /^\d+,?(\s|$)/.test(lines[j]); j++) take(lines[j].replace(/\s(P|I|O|--)(\s.*)?$/, ""));
  }
  return out;
}

/** El nombre de la pata en una fila: su puerto (RA6 en OSC2/CLKO/RA6) o la primera función (MCLR, OSC1, VUSB). */
function pinName(rowName) {
  const parts = rowName.split("/");
  return parts.find((p) => PORT.test(p)) || parts[0];
}

function build(family, spec, dfpDir) {
  const text = pdfText(path.join(dsDir, spec.pdf));
  let rawCache;
  const rawText = () => (rawCache ??= execFileSync("pdftotext", ["-raw", path.join(dsDir, spec.pdf), "-"], { maxBuffer: 64 * 1024 * 1024 }).toString("utf8"));
  const raw = spec.tables.some((t) => t.allocation) ? rawText() : "";
  const result = {};
  for (const table of spec.tables) {
    // tabla de asignación (una columna, con la alimentación) o tabla de descripción de patas (varias columnas)
    const parsed = table.allocation ? allocationRows(raw, table.title) : tableRows(text, table.title, table.columns.length);
    if (table.allocation) table.power = { [table.columns[0]]: parsed.power || {} };
    const { page } = parsed;
    if (!page) throw new Error(`${family}: no encontré la tabla "${table.title}"`);
    // `add`: filas que el PDF parte en dos líneas (RB7/PGD del 16F876A), escritas a mano
    // y reemplazan a la fila leída con el mismo nombre (18F2220: "1 1" sale "11")
    const added = (table.add || []).map(([name, ...nums]) => ({ name, nums }));
    const rows = table.rows ? table.rows.map(([name, ...nums]) => ({ name, nums })) : [...parsed.rows.filter((r) => !added.some((a) => pinName(a.name) === pinName(r.name))), ...added];
    if (!rows.length) throw new Error(`${family}: la tabla "${table.title}" no tiene filas legibles`);
    if (table.rows) {
      for (const r of parsed.rows) {
        const mine = rows.find((x) => pinName(x.name) === pinName(r.name));
        if (mine && mine.nums.some((n, i) => r.nums[i] != null && r.nums[i] !== n)) console.error(`  aviso ${table.title}: pdftotext da ${r.name} = ${r.nums.join("/")}; escrito ${mine.nums.join("/")}`);
      }
    }
    // tablas de una columna (TQFP64/TQFP80): la alimentación se lee del PDF ("VSS 9, 25, 41, 56")
    // (con -raw: en -layout los números de VSS caen en la línea de VDD)
    if (table.autoPower) table.power = { [table.columns[0]]: powerTokens(rawText(), table.title) };
    // alimentación tomada de una familia de referencia con la misma huella: cada número tiene que aparecer en la fila
    // VSS/VDD/NC del propio PDF (si no, se avisa); la cobertura 1..N de abajo la valida además
    else if (table.power && table.checkPower) {
      // con -raw cada fila de alimentación sale entera ("VSS 12, 31 6, 30, 6, 29" y su continuación "31"): cada número de
      // la referencia tiene que estar en la fila de su nombre; si no, la huella no es la misma y no se escribe nada
      const tokens = powerTokens(rawText(), table.title);
      for (const [pkg, byName] of Object.entries(table.power)) {
        for (const [name, list] of Object.entries(byName)) {
          const seen = new Set(tokens[name] || []);
          const absent = list.filter((n) => !seen.has(n));
          if (absent.length) throw new Error(`${table.title}: ${pkg} ${name} ${absent.join(", ")} no aparece en la fila ${name} del PDF (${[...seen].join(", ") || "sin fila"})`);
        }
      }
    }
    // grupos: PIC de una misma tabla con columnas distintas (18FXX8: el 248 en SPDIP28, el 448 en PDIP40/TQFP44/PLCC44)
    const groups = table.groups || [{ chips: table.chips, columns: table.columns.map((_, i) => i) }];
    for (const group of groups) for (const chip of group.chips) {
      const e = edc.loadFromDfp(dfpDir, chip);
      const edcPins = e.packages[0]?.pins || [];
      // funciones por nombre de pata (del EDC), con el puerto como nombre aunque el EDC ponga MCLR primero
      const fnsOf = (name) => {
        const p = edcPins.find((x) => x.name === name || x.functions.includes(name));
        return p ? [p.name, ...p.functions].filter((f) => f !== name) : [];
      };
      const packages = group.columns.map((col) => table.columns[col]).map((pkg, k) => {
        const col = group.columns[k];
        const pins = new Map();
        const put = (number, pin) => {
          // la misma pata repetida (fila "RE3 1 18 18 · See MCLR/VPP/RE3 pin") no es un conflicto
          if (pins.has(number) && pins.get(number).name === pin.name) return;
          if (pins.has(number)) throw new Error(`${chip} ${pkg}: la pata ${number} sale dos veces (${pins.get(number).name} y ${pin.name})`);
          pins.set(number, pin);
        };
        for (const r of rows) {
          const n = r.nums[col];
          if (n == null) continue;
          const name = pinName(r.name);
          if (/^(VDD|VSS|NC|AVDD|AVSS)$/.test(name)) continue;
          if (/^(VUSB|VCAP|VDDCORE)$/.test(name)) {
            put(n, { number: n, name, power: true });
            continue;
          }
          const port = /^R([A-K])(\d)$/.exec(name);
          const extra = r.name.split("/").filter((f) => f !== name);
          const seen = new Set([name.toUpperCase()]);
          const fns = [...fnsOf(name), ...extra].filter((f) => !seen.has(f.toUpperCase()) && seen.add(f.toUpperCase()));
          put(n, { number: n, name, ...(port ? { port: port[1], bit: Number(port[2]) } : {}), ...(name === "RE3" ? { input_only: true } : {}), functions: fns });
        }
        for (const [name, list] of Object.entries(table.power[pkg] || {})) for (const n of list) put(n, { number: n, name, power: name !== "NC" || undefined });
        const count = Number(/\d+$/.exec(pkg)[0]);
        const missing = [];
        for (let i = 1; i <= count; i++) if (!pins.has(i)) missing.push(i);
        if (missing.length || pins.size !== count) throw new Error(`${chip} ${pkg}: faltan las patas ${missing.join(", ")} (hay ${pins.size} de ${count})`);
        return { name: pkg, pin_count: count, source: table.cite || `${spec.ds} ${table.title.replace(/^TABLE /, "tabla ").replace(/:.*/, "")}, p.${page}`, pins: [...pins.values()].sort((a, b) => a.number - b.number).map(clean) };
      });
      // la columna DIP tiene que coincidir con el EDC cuando el EDC trae un DIP completo
      // la referencia: el DIP verificado del Device Pack del compilador si existe; si no, el EDC cuando su lista es un
      // PDIP (el del 16F887 se llama "EDC40" y va en el orden del TQFP)
      const dip = packages[0];
      const verified = (() => {
        try {
          return JSON.parse(fs.readFileSync(path.join(__dirname, chip.toLowerCase(), "pins.json"), "utf8")).packages.find((x) => x.name === dip.name && x.pins.length === dip.pin_count);
        } catch {
          return undefined;
        }
      })();
      const reference = verified ? verified.pins.map((p) => ({ name: p.name, functions: p.functions || [], power: p.power })) : /^PDIP/.test(e.packages[0]?.name || "") ? edcPins : [];
      if (/DIP|SOIC/.test(dip.name) && reference.length === dip.pin_count) {
        reference.forEach((p, i) => {
          const d = dip.pins[i];
          const names = [p.name, ...p.functions];
          if (!d.power && !p.power && !names.includes(d.name)) throw new Error(`${chip}: la pata ${i + 1} es ${d.name} en el datasheet y ${names.join("/")} en ${verified ? "el pins.json verificado" : "el EDC"}`);
        });
      }
      // encapsulados con la misma numeración que otro de la tabla (la columna "PDIP, SOIC" vale para los dos)
      for (const [copy, of] of Object.entries(table.same || {})) {
        const base = packages.find((x) => x.name === of);
        // con grupos, solo el grupo que tiene ese encapsulado (18FXX8: el SOIC28 es del 248/258, no del 448/458)
        if (!base) continue;
        packages.push({ ...base, name: copy, source: `${base.source} (misma numeración que ${of})` });
      }
      // varias tablas por PIC (16F887: PDIP, QFN y TQFP en tablas separadas): se juntan
      if (result[chip]) result[chip].packages.push(...packages);
      else result[chip] = { schema_version: 1, packages };
    }
  }
  return result;
}

function clean(p) {
  const o = {};
  for (const [k, v] of Object.entries(p)) if (v !== undefined && !(Array.isArray(v) && !v.length && k === "functions" && p.power)) o[k] = v;
  return o;
}

let ok = true;
for (const family of wanted.length ? wanted : Object.keys(FAMILIES)) {
  const spec = FAMILIES[family];
  if (!spec) {
    console.error(`familia desconocida: ${family}`);
    ok = false;
    continue;
  }
  try {
    for (const [chip, pins] of Object.entries(build(family, spec, dfp))) {
      const dir = path.join(out, chip.toLowerCase());
      fs.mkdirSync(dir, { recursive: true });
      // con Device Pack del compilador (device.json) los encapsulados van en packages.json: el validador de su pins.json no
      // admite patas NC ni funciones sin periférico, y el configurador lee los dos archivos
      const file = fs.existsSync(path.join(dir, "device.json")) ? "packages.json" : "pins.json";
      fs.writeFileSync(path.join(dir, file), `${JSON.stringify(pins, null, 2)}\n`);
      console.log(`${chip}: ${pins.packages.map((p) => p.name).join(", ")}`);
    }
  } catch (error) {
    console.error(error.message);
    ok = false;
  }
}
process.exit(ok ? 0 : 1);
