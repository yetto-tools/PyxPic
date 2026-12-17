# Clasificación de las pruebas que usan el simulador viejo

Generado por `tools/clasificar_pruebas_sim.py`. Una prueba cuenta en la categoría de su archivo (la más restrictiva de lo que use).

| Categoría | Pruebas | Qué pasa con ellas |
|---|---:|---|
| nucleo | 136 | Solo usan la API común: corren (o pueden correr) en los dos motores con `SimApi`. |
| pines | 59 | Esperan el modelo de pines (M3): `PinApi` aún no la implementa el motor nuevo. |
| atajos | 438 | Usan atajos del simulador viejo (colas de bytes de UART, `adc_inputs`, esclavos I2C virtuales...): se traducen a formas de onda en pines o se quedan con el motor viejo. |

Total: 633 pruebas en 56 archivos.

## nucleo

| Archivo | Pruebas | Usa |
|---|---:|---|
| `crates\pyxpic-cli\tests\cli.rs` | 58 | — |
| `crates\pyxpic-cli\tests\debug.rs` | 3 | — |
| `crates\pyxpic-pic14\tests\asmfn.rs` | 20 | — |
| `crates\pyxpic-pic14\tests\bits.rs` | 17 | — |
| `crates\pyxpic-pic14\tests\fixed.rs` | 12 | — |
| `crates\pyxpic-pic14\tests\ports.rs` | 7 | — |
| `crates\pyxpic-pic14\tests\regs.rs` | 7 | — |
| `crates\pyxpic-pic14\tests\text_ord.rs` | 3 | — |
| `crates\pyxpic-pic14\tests\wide32.rs` | 7 | — |
| `crates\pyxpic-sim-conformance\tests\corpus.rs` | 1 | — |
| `crates\pyxpic-sim-conformance\tests\mssp.rs` | 1 | — |

## pines

| Archivo | Pruebas | Usa |
|---|---:|---|
| `crates\pyxpic-pic14\tests\gpio.rs` | 8 | \pin\(, \set_input\( |
| `crates\pyxpic-pic14\tests\sim.rs` | 17 | \pin\( |
| `crates\pyxpic-pic14\tests\tables.rs` | 12 | \pin\( |
| `crates\pyxpic-pic14\tests\text_parse.rs` | 8 | \pin\( |
| `crates\pyxpic-pic14\tests\time.rs` | 14 | \pin\( |

## atajos

| Archivo | Pruebas | Usa |
|---|---:|---|
| `crates\pyxpic-c\tests\compile.rs` | 19 | \eeprom\b, \interrupt\(\) |
| `crates\pyxpic-c\tests\dino.rs` | 1 | \eeprom\b, \eeprom_violations, \i2c\b, \interrupt\(\) |
| `crates\pyxpic-cli\src\monitor.rs` | 10 | \fosc_hz, \uart_tx\b |
| `crates\pyxpic-cli\tests\digital.rs` | 1 | \core_only |
| `crates\pyxpic-pic14\tests\adc.rs` | 27 | \adc_inputs, \adc_violations, \fosc_hz, \pin\( |
| `crates\pyxpic-pic14\tests\arrays.rs` | 14 | \adc_inputs, \adc_violations, \interrupt\(\), \pin\( |
| `crates\pyxpic-pic14\tests\asm_examples.rs` | 6 | \adc_inputs, \eeprom\b, \pin\(, \uart_feed9?\(, \uart_tx\b |
| `crates\pyxpic-pic14\tests\banks.rs` | 6 | \interrupt\(\) |
| `crates\pyxpic-pic14\tests\basic.rs` | 33 | \adc_inputs, \eeprom\b, \interrupt\(\), \pin\(, \uart_feed9?\(, \uart_tx\b |
| `crates\pyxpic-pic14\tests\board.rs` | 11 | Sim::device, \adc_inputs, \board\(, \call_stack\(, \pin_level\(, \schedule_input\(, \set_input\( |
| `crates\pyxpic-pic14\tests\clock.rs` | 26 | \fosc_hz, \pin\(, \uart_tx\b |
| `crates\pyxpic-pic14\tests\codegen.rs` | 26 | \interrupt\(\) |
| `crates\pyxpic-pic14\tests\comparator.rs` | 14 | \adc_inputs |
| `crates\pyxpic-pic14\tests\eeprom.rs` | 15 | \eeprom\b, \eeprom_violations, \interrupt\(\) |
| `crates\pyxpic-pic14\tests\i2c.rs` | 11 | \fosc_hz, \i2c\b, \pin\(, \uart_tx\b |
| `crates\pyxpic-pic14\tests\i2c_modulo.rs` | 16 | \i2c\b, \uart_tx\b |
| `crates\pyxpic-pic14\tests\no_common.rs` | 1 | \interrupt\(\) |
| `crates\pyxpic-pic14\tests\overlay.rs` | 3 | \interrupt\(\) |
| `crates\pyxpic-pic14\tests\pages.rs` | 10 | \interrupt\(\), \pin\( |
| `crates\pyxpic-pic14\tests\pic16f628a.rs` | 9 | \eeprom\b, \fosc_hz, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\pic16f876a.rs` | 8 | \eeprom\b, \fosc_hz, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\picaxe.rs` | 14 | \fosc_hz, \uart_tx\b |
| `crates\pyxpic-pic14\tests\pwm.rs` | 18 | \adc_inputs, \pwm_events |
| `crates\pyxpic-pic14\tests\runtime.rs` | 19 | \interrupt\(\), \pin\( |
| `crates\pyxpic-pic14\tests\spi_modulo.rs` | 8 | \i2c\b, \spi\b |
| `crates\pyxpic-pic14\tests\timer.rs` | 8 | \timer_events |
| `crates\pyxpic-pic14\tests\timer_long.rs` | 8 | \fosc_hz, \pin\( |
| `crates\pyxpic-pic14\tests\uart.rs` | 23 | \fosc_hz, \pin\(, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\uart9.rs` | 9 | \fosc_hz, \pin\(, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\uart_examples.rs` | 12 | \adc_inputs, \adc_violations, \fosc_hz, \pin\(, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\uart_fmt.rs` | 9 | \fosc_hz, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\uart_line.rs` | 8 | \fosc_hz, \uart_feed9?\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-pic14\tests\uart_text.rs` | 11 | \fosc_hz, \pin\(, \uart_tx\b, \uart_violations |
| `crates\pyxpic-sim-conformance\tests\adc.rs` | 1 | \adc_inputs, \set_input\( |
| `crates\pyxpic-sim-conformance\tests\ccp.rs` | 3 | Sim::device, \pwm_events, \schedule_input\(, \set_input\( |
| `crates\pyxpic-sim-conformance\tests\comparator.rs` | 2 | \adc_inputs, \set_input\( |
| `crates\pyxpic-sim-conformance\tests\eeprom.rs` | 3 | \eeprom\b, \eeprom_violations |
| `crates\pyxpic-sim-conformance\tests\eusart.rs` | 4 | \uart_feed9?\(, \uart_tx\b |
| `crates\pyxpic-sim-conformance\tests\lockstep.rs` | 2 | \core_only |
| `crates\pyxpic-sim-conformance\tests\system.rs` | 9 | Sim::device, \board\(, \fosc_hz, \timer_events |

