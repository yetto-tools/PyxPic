/* `getch` por defecto: no hay entrada (devuelve EOF). Lo usa getchar; el programa la reemplaza con su propia `int getch(void)`. Va en su propio archivo: junto
   a `putch` obligaria a enlazar la de la biblioteca y chocaria con la que defina el programa. */
int getch(void) { return -1; }
