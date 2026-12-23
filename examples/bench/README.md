# Montajes de banco para PIC16F887

Desde la raíz del repositorio:

```text
cargo run --locked -p pyxpic-cli -- bench run examples/bench/led-con-resistencia.json --hex examples/bench/led.hex
```

**Firmware.** Los tres HEX salen de las fuentes de `firmware/` (PIC-AS) y la prueba `the_bench_firmware_is_rebuilt_byte_for_byte_from_its_sources` los reensambla y exige que coincidan byte a byte:

```text
pyxpic asm examples/bench/firmware/led.s -Wl,-presetVec=0h -o examples/bench/led.hex
pyxpic asm examples/bench/firmware/i2c.s -Wl,-presetVec=0h -o examples/bench/i2c.hex
pyxpic asm examples/bench/firmware/fuente.s -Wl,-presetVec=0h -o examples/bench/fuente.hex
```

Los pares LED, I²C y fuente comparten el mismo HEX dentro de cada experimento. Cambian la resistencia serie, las resistencias de subida o el condensador de desacoplo, respectivamente. El caso I²C verifica la condición Start y las banderas del MSSP. El de fuente aplica el mismo escalón de carga y observa la tensión de VDD y un contador de RAM.

## Formato v1

- `device` identifica el PIC16F887. `nets` declara redes por nombre. `GND` existe de forma implícita. `pins` vincula los pines del PIC con sus redes.
- `power` vincula VDD y declara la corriente de ejecución y resistencia en apagado. Son parámetros del montaje expresados en amperios y ohmios.
- Cada entrada de `parts` lleva `name` y un objeto `part` con `type`. Los tipos son `supply`, `resistor`, `capacitor`, `load`, `led` y `button`. Los valores usan voltios, ohmios, faradios y amperios. Los escalones de carga se expresan como pares de picosegundos y amperios. Un pulsador puede iniciar cerrado con `pressed`.
- `i2c` es opcional y asigna las redes de SDA y SCL, conectadas a RC4 y RC3. No agrega resistencias implícitas. Los dispositivos esclavos virtuales quedan fuera de este formato.
- `watch` permite registrar direcciones de memoria con un nombre. La salida indica los estados del firmware y de reset junto a las tensiones.
- `duration_ps` y `sample_period_ps` describen el intervalo pedido. Cada muestra lleva su instante real, al final de una instrucción o paso de reset. El paso puede rebasar el instante solicitado. No se interpolan tensiones y los diagnósticos conservan el instante que reporta el motor.

`referencias.json` conserva resultados de regresión de PyxPic con tolerancias. Son resultados simulados. Ejecutá `cargo test --locked -p pyxpic-cli --test bench` para verificar desde la CLI los seis montajes y el rechazo de una conexión inválida.
