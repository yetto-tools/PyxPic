/* `putch` por defecto: descarta el caracter. Solo se enlaza si el programa usa printf o puts sin definir el suyo (como XC8, que compila un
   programa que solo usa sprintf sin que el usuario escriba `putch`). */
void putch(char c) { (void)c; }
