# Sesiones y Resonancia — nota de diseño

**Estado:** primera rebanada implementada en la app (12 dic 2026); el mock sigue siendo la referencia de interacción.
**Mock:** `mock-sync-devices.html` (artefacto local, no se commitea).

## Problema

“Reproducir en” mezclaba dos cosas distintas: mover la reproducción a otro equipo y mirar lo que otro equipo está haciendo. En una casa con desktop, móvil y TV cada equipo puede estar en una sesión distinta; tocar una canción en el desktop no debería cortar lo que suena en la TV.

También faltaba nombrar la reproducción compartida. “Jam” y “Connect” son marcas de Spotify y no se usan en la UI, los docs ni el código. La función se llama **Resonancia**.

## Tres conceptos

| Concepto | Qué es | Qué no es |
|---|---|---|
| **Sesión** | Estado persistente de un equipo: pista, cola, posición, reproducción, aleatorio y repeat. | No es una copia de la sesión de otro equipo. |
| **Sintonizar** | Ver y controlar la sesión de otro equipo desde el equipo local, oyendo su audio acá. | No mueve la sesión, no la pausa y no la convierte en la tuya. |
| **Resonancia** | Una sola sesión compartida por varios equipos o personas, en el mismo instante. | No es un jam de nombres ni una marca; es sincronía con intención. |

## Modelo

### Cada equipo tiene su sesión

- A = desktop, B = móvil, C = TV. Cada una conserva su pista, cola y posición.
- La sesión local (A) es la única que el equipo reproduce por su cuenta.
- Las demás sesiones se consultan por red; no se pisan al abrir la hoja de dispositivos.

### Sintonizar B desde A

1. A se pausa y guarda su estado exacto: pista, cola, posición y si estaba sonando.
2. La interfaz se convierte en un espejo en vivo de B: portada, letra, cola, posición y controles.
3. B **sigue sonando**. El desktop escucha el audio de B localmente; si B está en la misma habitación, la compensación de red evita el eco.
4. Los controles (play/pausa, siguiente, seek, cola, letra) actúan sobre B, no sobre A.
5. “Volver a mi sesión” restaura A en el mismo punto y con el mismo estado de reproducción.

Sintonizar es temporal. No se pierde A; no se pausa B.

### Resonancia

- Se crea desde la sesión propia; todos los equipos que se suman comparten la misma pista, cola y posición.
- El anfitrión decide si los invitados pueden controlar o solo sumar temas.
- Código de invitación; la sala puede ser “solo mis equipos” o incluir personas.
- El desfase de red se compensa por equipo y se muestra en milisegundos; el resultado es la misma canción en el mismo instante.
- Al cerrarla, el anfitrión conserva el avance de la sesión compartida y cada invitado vuelve a su sesión propia.

## Comportamiento

| Vista | Qué muestra | Los controles afectan | Sesión local A | Equipo remoto |
|---|---|---|---|---|
| Propia | A | A | Suena | No cambia |
| Sintonizando B | B | B | En pausa, guardada | Sigue sonando |
| Resonancia | Sesión compartida | Todos los miembros | Miembro de la resonancia | Miembro de la resonancia |

- En sintonía, la barra inferior y la letra pertenecen a B; el botón de dispositivos sigue mostrando los tres equipos.
- La hoja de dispositivos muestra cada sesión con portada, pista, posición y estado. No hay “Mover aquí”: hay “Sintonizar”.
- La cola abierta durante la sintonía es la de B y avisa que los cambios se aplican allí.
- Resonancia no usa un interruptor de sincronía aparte: la sincronía compensada vive dentro de la tarjeta de Resonancia.
- Nada de píldoras flotantes: banner rectangular de sintonía, botones integrados y radios pequeños.

## Copia

- “Tu sesión en **PC de Akimi**”.
- “Sintonizando **Pixel 9** · su audio suena acá y allí”.
- “Volver a mi sesión”.
- “Resonancia · 3 equipos en sincronía”.
- “Sincronía compensada · 10 ms”.
- “Cerrar resonancia”.
- Prohibido en la UI: “Jam”, “Connect”, “Sesión de grupo”, “Mover aquí”.

## Implementación (notas para después)

- El contrato de sync necesita un descriptor de sesión por equipo: pista, cola, posición, `playing`, `updated_at` y un id de sesión. No alcanza con `now_playing`.
- Sintonizar requiere dos canales: leer el estado de B y enviarle controles. El audio local de B necesita stream o reloj compartido; si no se puede, el mock ya separa “ver” de “mover”.
- La posición de A se guarda antes de sintonizar y se restaura al salir; no se toca la sesión de B.
- Resonancia usa la sesión del anfitrión como fuente, miembros con permiso y offsets calculados por RTT/reloj. El cierre copia el avance al anfitrión.
- Persistencia: A sobrevive a la sintonía y a la resonancia; B y C sobreviven a la resonancia. Nada de un estado global único.
- La UI debe tolerar que un equipo se desconecte: la sesión se muestra como “sin conexión”, no se borra.

## Filosofía (semilla, no texto final)

Ciacco aparece en el Infierno de Dante entre los glotones del tercer círculo: el nombre carga apetito, memoria y castigo, pero también la idea de que lo que se consume deja huella. No conviene tomar el infierno al pie de la letra; conviene quedarse con los **círculos** como capas de escucha:

- **Círculo propio:** lo que suena en mi equipo, mi cola, mi momento.
- **Círculo de mis equipos:** las sesiones que puedo sintonizar sin interrumpirlas.
- **Círculo de resonancia:** la sesión que comparto con otros y que suena igual en todos.

Sintonizar es ajustar un receptor a otra frecuencia: se escucha sin poseer la emisora. Resonar es vibrar con otro sin dejar de ser uno; dos fuentes distintas que comparten el instante. La Resonancia no copia la música: comparte el presente.

Palabras para el copy y la web: *frecuencia, antena, círculo, eco, cuerda, compás, umbral*. Evitar el infierno literal, el fuego y el castigo; la marca es nocturna, cálida y de escucha, no de condena.

## Aceptación del mock

- A → B → C: la interfaz cambia de portada, letra, cola y controles; A queda en pausa y vuelve en el mismo segundo.
- B sigue avanzando mientras se la sintoniza.
- Resonancia: los tres equipos muestran la misma pista y posición; offsets relativos; cola compartida; permiso y cierre.
- Sin “Jam” ni “Connect” visibles.
- Desktop 1440×900 y móvil 390×844 sin overflow; hoja inferior opaca y alcanzable.
- `node mock-v3-test.mjs` 35/35.

## Implementación en la app

- Hoja de dispositivos abierta desde la letra (botón en las acciones de letra); muestra la sesión local y la remota emparejada.
- Sintonizar: pausa la sesión local solo si estaba sonando, espeja portada, pista, posición y controles de la remota; “Volver a mi sesión” restaura la local en el mismo punto.
- Resonancia: exige marcar al menos un equipo (el local es anfitrión y va fijo). La remota recibe pista, posición y play/pausa; un reconciliador cada 2.5 s corrige pista y deriva > 750 ms.
- Código: `src/lib/stores/devices.svelte.ts`, `src/lib/components/DeviceSessionsSheet.svelte`, entry points en `src/lib/views/NowPlayingView.svelte`.
- Límites: usa el pairing LAN existente (un solo equipo remoto); no hay sesión por equipo, cola compartida ni multi-dispositivo/7.1 todavía.

## Alcance

- El mock es una prueba de interacción, no de red real. No hay audio, TLS, cuentas ni pairing.
- La implementación actual usa el pairing LAN existente (un remoto); un protocolo de sesión por equipo sigue pendiente.
- Resonancia no usa marcas de terceros; su nombre y su filosofía son propios.
