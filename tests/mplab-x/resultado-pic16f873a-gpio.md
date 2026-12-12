# Resultado: PIC16F873A GPIO

- Estado: **aprobado** (ejecutado con `mdb`, el depurador de línea de comandos de MPLAB X, no con la GUI)
- Fecha y responsable: 2026-12-11, ejecutado por Claude Code a petición de Erick
- PC y sistema operativo: Windows 11 Pro 10.0.26300
- Commit de PyxPic: c19b8bb732 (develop local con test/mplab-x-simulator integrada)
- Versión de MPLAB X y Simulator: MPLAB X IDE v6.35, simulador (`hwtool sim`)
- Nombre y versión del DFP: Microchip.PIC16Fxxx_DFP 1.9.176. El HEX se compiló con `devices/pic16f873a` del repositorio, no con `device from-dfp`
- SHA-256 del HEX: 227783ed9d993545b363a9d88dea3ba50c43fedd1de0f6bbfc4c73f14558efce
- Soporte del dispositivo y GPIO en esta versión: el simulador carga el PIC16F873A y modela RA0 (entrada) y RB0 (salida)
- Frecuencia configurada: 4 MHz (`set oscillator.frequency 4`)
- TRISA completo: 0x3F (bit 0 = 1, entrada)
- TRISB completo: 0xFE (bit 0 = 0, salida)
- ADCON1 completo y bits PCFG3:PCFG0: 0x06, PCFG = 0110 (entradas digitales)
- RA0 bajo: PORTA.0 = 0; PORTB.0 = 0
- RA0 alto: PORTA.0 = 1; PORTB.0 = 1
- RA0 bajo de nuevo: PORTA.0 = 0; PORTB.0 = 0
- Evidencia: `guion-mdb-pic16f873a.txt` (guion) y `evidencia-mdb-pic16f873a.txt` (salida) en este directorio
- Observaciones, errores o limitaciones: los estímulos se aplicaron con `write pin RA0 low/high` y se avanzó con `stepi 60` entre cada uno. Los `SocketException` de mDNS que imprime `mdb` son ruido de red y no afectan. No valida temporización, UART, interrupciones ni comportamiento eléctrico real.
