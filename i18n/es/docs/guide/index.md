# Guía del usuario { #user-guide }

Chronon es un perfilador por muestreo (sampling profiler) de alto rendimiento para aplicaciones Python.
Se conecta desde fuera a procesos en ejecución y lee las trazas de pila
directamente de la memoria del proceso, sin inyectar código, instalar agentes ni
reiniciar nada. Como la observación ocurre externamente, la aplicación
perfilada se ejecuta a máxima velocidad y no sabe que la están observando.

Chronon está escrito en Rust y es compatible con CPython 3.13 a 3.15 oficial en
Linux y macOS, incluidas las compilaciones free-threaded. CPython 3.12 requiere
el parche de offsets de depuración de Chronon.


## Inicio rápido { #quick-start }

Perfila un pipeline de datos y genera un flamegraph:

```bash
chronon run -- python3 pipeline.py
```

Conéctate a un proceso en ejecución durante 30 segundos:

```bash
chronon run --pid 12345 --duration 30
```

Obtén un volcado instantáneo de la pila de todos los hilos:

```bash
chronon dump --pid 12345
```

Abre el archivo `.svg` resultante en cualquier navegador web para ver una
visualización interactiva en la que puedes hacer clic para ampliar rutas de llamadas concretas.


## Contenido de esta sección { #whats-in-this-section }

Esta sección sigue el marco [Diataxis](https://diataxis.fr/).
Cada página tiene un propósito distinto:

- **[Tutorial](tutorial.md)**; Un recorrido práctico de principio a fin.
  Instalarás Chronon, perfilarás un programa real, leerás el flamegraph,
  probarás el modo CPU, te conectarás a un proceso en ejecución, harás un volcado de pila y
  elegirás un formato de salida. Empieza aquí si nunca has usado Chronon
  antes.

- **[Guías prácticas](how-to.md)**; Recetas orientadas a tareas. Cada una
  aborda un objetivo concreto: perfilar en modo CPU, identificar la contención
  del GIL, capturar pilas nativas híbridas, perfilar subprocesos,
  usar el canal de control para comandos en tiempo de ejecución, analizar un volcado de memoria (core dump),
  configurar los permisos de la plataforma y más. Ve directamente a la receta
  que corresponda a tu situación.

- **[Conceptos](concepts.md)**; Lectura de fondo que ayuda a entender el resto.
  Trata el perfilado por muestreo, los modos de perfilado y el estado de los hilos,
  la anatomía de un flamegraph, los formatos de salida, el desenrollado de pilas nativas, el muestreo
  bloqueante frente a no bloqueante, los canales de control en tiempo de ejecución, la orquestación
  de subprocesos y el análisis de volcados de memoria.

- **[Referencia de la CLI](cli-reference.md)**; Referencia completa de comandos y
  opciones de los tres subcomandos (`run`, `dump`, `replay`).
  Incluye cada flag, su valor predeterminado y ejemplos de uso.

Los detalles de implementación están en la sección
**[Cómo funciona Chronon](../internals/index.md)**: una visión general
de la arquitectura seguida del diseño y los detalles de implementación
de cada subsistema.

Para perfilar y analizar desde código Python, consulta la sección
**[API de Python](../python-api/index.md)**.
