# Modo infinito — nota de diseño (posterior a v4.7.0)

## Problema

Poner un álbum y que termine en bucle hace que el usuario pierda la noción del tiempo: sigue sonando lo mismo durante horas sin darse cuenta y le da la sensación de estar atrapado. La alternativa no es “recomendar cualquier cosa”, sino continuar con sentido y cambiar de a poco.

## Qué hace

- **No es un bucle.** Cuando termina la cola con `repeat` apagado, en vez de repetirla sigue con pistas nuevas de la biblioteca.
- **Semilla:** el último tema, álbum o cola que el usuario eligió.
- **Similitud:** tonalidad (rueda de Camelot), BPM, energía, timbre/embedding cuando exista y metadatos (artista, álbum, género).
- **Deriva gradual:** empieza cerca de la semilla y, cada bloque de pistas, amplía el rango hasta poder tocar cualquier cosa de la biblioteca. La deriva no da saltos bruscos.
- **Motivo visible:** cada pista añadida dice por qué está (“misma tonalidad”, “mismo pulso”, “cerca del ánimo”) para que la selección no parezca aleatoria.

## Motor

- `score = similitud(tonalidad, BPM, energía, timbre) + bonus de metadatos`.
- Se elige entre el top-K con una muestra ponderada, no siempre la primera, para que dos sesiones no sean idénticas.
- `drift` crece por bloque (p. ej. +0.08 cada 5 pistas) y se reinicia al cambiar de semilla o al pedir “volver al inicio”.
- Anti-repetición: no repetir las últimas 50 pistas ni el mismo artista en las últimas 5 (configurable).
- Local-first: usa el análisis que ya existe; si no hay análisis, cae a artista/álbum/género/BPM de etiquetas. Sin nube y sin LLM.

## UI

- Interruptor **“Modo infinito”** integrado en el encabezado de la hoja de cola; nada de píldoras flotantes.
- Las pistas añadidas se marcan como `Infinito` y muestran el motivo.
- Acciones: **Anclar onda** (congela la deriva), **Explorar más** (sube la deriva) y **Volver al inicio** (reinicia la semilla).
- Si `repeat` está activo, repeat gana. Si el usuario puso un álbum, el modo solo entra cuando el álbum termina; nunca interrumpe lo que eligió.
- Apagar el modo corta la cola infinita en la pista actual y vuelve al comportamiento normal.

## Bordes

- Biblioteca chica: relajar la similitud, evitar repeticiones inmediatas y avisar que la variedad es limitada.
- Sin análisis: no bloquear el modo; usar el fallback de metadatos.
- Al cerrar la app o cambiar de dispositivo, la cola infinita no queda “pegada”: se guarda la semilla y el historial reciente, o se descarta limpiamente.
- No usar el modo para saltarse un álbum que el usuario está escuchando: solo actúa al terminar la cola.

## Aceptación

- Simulación determinista de 100 elecciones: 0 pistas repetidas en las últimas 50, 0 mismo artista en las últimas 5, `drift` no decreciente y apagar no agrega más pistas.
- Test unitario del selector con semilla fija.
- Verificación visual de la hoja de cola en móvil y desktop.

## Alcance

- Queda fuera de 4.7.0; es una idea para después.
- No requiere LLM ni backend: reutiliza el análisis local existente y, cuando esté, los embeddings de similitud.
