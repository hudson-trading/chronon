# Referencia de la CLI { #cli-reference }

Referencia completa de comandos y opciones de Chronon. Si prefieres un recorrido
orientado a tareas, empieza por el [Tutorial](tutorial.md). Para saber qué modo
elegir, consulta [Conceptos: Modos de perfilado](concepts.md#profiling-modes-and-thread-state).


## Comandos { #commands }

Chronon ofrece tres subcomandos:

| Comando | Propósito |
|---------|---------|
| `run` | Perfila un proceso y genera la salida |
| `dump` | Volcado de pila puntual con contexto de código fuente |
| `replay` | Convierte un perfil binario a otro formato de salida |


---


## `chronon run` { #chronon-run }

Perfila un proceso conectándote a un PID en ejecución o lanzando un comando.

```
chronon run [OPTIONS] [-- COMMAND...]
chronon run --pid <PID> [OPTIONS]
```

### Selección del objetivo { #target-selection }

Se requiere una de estas opciones:

| Opción | Descripción |
|--------|-------------|
| `--pid <PID>`, `-p <PID>` | Se conecta a un proceso en ejecución por su PID |
| `-- COMMAND...` | Lanza un comando y lo perfila |

Chronon es flexible, pero aun así insiste en que elijas un objetivo real.


### Opciones de muestreo { #sampling-options }

Para obtener orientación práctica sobre cómo elegir `wall`, `cpu`, `gil`, `all` y
`exception`, consulta [Conceptos: Modos de perfilado](concepts.md#profiling-modes-and-thread-state).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--rate <RATE>`, `-r <RATE>` | `100` | Frecuencia de muestreo por hilo capturado. Valores: `100`, `1k`, `10k`, `100k`, `1m`, decimales como `12.3k`, o `0`/`max` para el máximo |
| `--duration <DURATION>`, `-d <DURATION>` | `0` | Duración del perfilado. Acepta sufijos de unidad: `30`, `30s`, `1.5m`, `250ms`, `2h`. Los números sin unidad son segundos. `0` significa hasta que el proceso termine o se pulse Ctrl+C |
| `--mode <MODE>` | `wall` | Modo de muestreo (sampling): `wall`, `cpu`, `gil`, `all`, `exception` |
| `--blocking` | desactivado | Suspende los hilos durante cada muestra para obtener instantáneas coherentes |
| `--syscalls` | desactivado | En Linux, añade la syscall bloqueada actual como un marco hoja sintético y resuelve recursos y rutas cuando es posible |

!!! warning "Una frecuencia alta con `--blocking` puede ralentizar el objetivo"

    El modo bloqueante pausa los hilos en cada muestra. Con frecuencias muy altas, el tiempo
    de pausa puede dominar el tiempo de ejecución. Empieza con `--rate 1k` y súbelo solo si es necesario.

`--syscalls` toma una instantánea de mejor esfuerzo de `/proc/<pid>/task/<tid>/syscall`
inmediatamente después de cada captura de pila. Los descriptores de archivo se resuelven mediante
el `/proc/<tid>/fd` de la tarea muestreada, y los punteros a rutas se leen de
`/proc/<pid>/mem` cuando hay permiso. Estas consultas no son atómicas respecto a la instantánea
de la syscall, así que un objetivo que reemplace a la vez un descriptor o una ruta puede
generar una condición de carrera con el recurso mostrado.
Si los argumentos no se pueden decodificar, el nombre de la syscall sigue siendo la hoja más profunda
bajo la pila capturada. Aparece ahí en Firefox Profiler y como la banda superior
en un flamegraph convencional con la raíz abajo.
Esto supone que el objetivo y Chronon usan la misma ABI de syscalls de Linux. La opción
entra en conflicto con `--gecko-skip-idle`, que descartaría las muestras bloqueadas que
esta función pretende mostrar.


### Opciones de pila { #stack-options }

Para conocer el comportamiento y las ventajas e inconvenientes de las pilas híbridas Python + nativas, consulta
[Guía práctica: Pilas híbridas](how-to.md#how-to-capture-hybrid-python-native-stacks).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--native` | desactivado | Captura pilas híbridas Python + nativas (C/C++/Rust) |
| `--native-only` | desactivado | Perfila como binario nativo y omite la detección de Python |
| `--subinterpreters` | desactivado | Incluye todos los intérpretes de Python; de forma predeterminada solo se muestrea el intérprete principal |
| `--native-all-threads` | desactivado | Muestrea todos los hilos del sistema operativo, no solo los de Python (requiere `--native`) |
| `--native-symbols <LEVEL>` | `full` | Nivel de detalle de los símbolos nativos: `dynsym` lee solo los símbolos dinámicos ELF exportados sin archivos de depuración, `functions` resuelve todos los nombres de función disponibles sin DWARF, y `full` añade líneas de código fuente y marcos inline; los marcos sin resolver usan módulo+desplazamiento |
| `--with-gsym` | desactivado | Solo Linux. Genera en segundo plano los archivos GSYM que falten e implica `--native-symbols full`; los archivos GSYM existentes se leen sin esta opción |
| `--native-stack-size <BYTES>` | valor predeterminado del motor | Tamaño máximo de captura de la pila nativa en bytes (requiere `--native`, `--native-only` o `--perf`; el modo perf limita el valor a 65528) |
| `--native-max-frames <FRAMES>` | valor predeterminado del motor | Número máximo de marcos nativos que se desenrollan antes de truncar (requiere `--native` o `--native-only`) |
| `--show-python-runtime` | desactivado | Muestra los marcos del runtime de Python (internos de libpython) en los modos nativo y perf |
| `--no-gc` | desactivado | Excluye los marcos de recolección de basura |
| `--opcodes` | desactivado | Inserta marcadores sintéticos de opcode por marco en las pilas capturadas (funciona mejor con `--format stackcollapse`) |
| `--show-importlib` | desactivado | Muestra la torre de arranque `_find_and_load_unlocked` sin procesar en lugar de los marcos sintéticos `<import foo.bar>` predeterminados. Es útil para depurar la propia maquinaria de importación. Consulta [Guía práctica: Encontrar importaciones lentas](how-to.md#how-to-find-slow-imports). |
| `--perf` | desactivado | Solo Linux. Muestrea con Linux perf en lugar del muestreador propio de Chronon: pilas de Python, nativas y del kernel, solo tiempo de CPU |
| `--kernel <BOOL>` | `true` | Solo Linux. Captura pilas del kernel en modo perf (requiere `--perf`) |

!!! note "Interacciones entre opciones"

    `--native` añade marcos nativos a las pilas de Python. De forma predeterminada, el modo nativo
    filtra los internos de libpython (el bucle de evaluación, el asignador de objetos, etc.)
    para que la salida se centre en lo importante. Usa `--show-python-runtime` para incluirlos.

    `--native-only` omite por completo la detección de Python y no se combina con `--native`.

    En Linux, `functions` lee `.symtab` de ELF cuando está disponible y recurre a
    `.dynsym` si no lo está. Nunca carga DWARF, así que conserva los nombres de función C/C++ disponibles,
    pero omite las líneas de código fuente y los marcos inline.

!!! note "Modo perf"

    `--perf` registra mediante los eventos perf del kernel en lugar de leer la
    memoria del objetivo. Captura marcos de Python, nativos y del kernel en una sola
    traza y muestrea solo el tiempo de CPU (los hilos bloqueados o dormidos no
    aparecen). Añade `--subprocesses` para incluir los procesos hijo en la misma
    traza. Los marcos de Python necesitan soporte de perf en el objetivo: los comandos lanzados
    reciben `PYTHONPERFSUPPORT=1` automáticamente. En el modo de conexión con `--pid`,
    los marcos de Python solo se resuelven si el objetivo ya se ejecuta con `-X perf`
    o `PYTHONPERFSUPPORT=1`; en caso contrario, Chronon muestra una advertencia y aun así registra
    las pilas perf que puede. Se admiten todos los formatos de salida, incluida la salida binaria
    que `chronon replay` puede reprocesar. Las únicas opciones de pila que se aplican
    en modo perf son `--kernel`, `--native-stack-size` y
    `--show-python-runtime`; se rechazan las opciones que ajustan el muestreador propio de Chronon,
    entre ellas `--mode`,
    `--blocking`, `--native`, `--native-only`, `--native-all-threads`,
    `--native-symbols`, `--native-max-frames`,
    `--no-gc`, `--no-cache`, `--opcodes`,
    `--show-importlib`, `--control`,
    `--startup-timeout`, `--poll-interval`, `--merge` y
    `--merge-downsample`. Las ejecuciones sin privilegios suelen necesitar
    `kernel.perf_event_paranoid=-1` o CAP_PERFMON; los fallos también pueden
    deberse al presupuesto de bloqueo de memoria del ring buffer de perf
    (`kernel.perf_event_mlock_kb`) o a un valor de
    `--native-stack-size` demasiado grande. Si solo se bloquean las pilas del kernel, vuelve a intentarlo con
    `--kernel false` para obtener solo pilas de espacio de usuario.


`chronon run` selecciona el ID de intérprete 0 de forma predeterminada. Añade `--subinterpreters`
para incluir otros intérpretes. Los intérpretes anidados en un mismo hilo del sistema operativo producen una
pila y un peso de muestra, con marcadores `<interpreter N>` que identifican sus
segmentos de pila de Python. Los hilos dormidos que han liberado el GIL siguen siendo visibles
en el modo wall.

`--subinterpreters` no se puede combinar con `--native-only` ni con `--perf`. Perf usa
su propia ruta de muestreo y no aplica la selección de intérpretes. Con
`--native --native-all-threads`, los hilos de intérpretes excluidos pueden seguir apareciendo como
pilas nativas; `--subinterpreters` controla qué marcos de Python se incluyen.

### Opciones de salida { #output-options }

Para conocer los detalles de flujo de trabajo de cada formato, consulta
[Conceptos: Formatos de salida](concepts.md#output-formats).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | Formato de salida: `flamegraph`, `binary`, `gecko`, `speedscope`, `chrometrace`, `stackcollapse`, `pprof`, `pyroscope`. Repítela una vez para combinar un formato local con Pyroscope. |
| `--output <FILE>`, `-o <FILE>` | automático | Ruta del archivo de salida. Valor predeterminado: `profile.<ext>` |
| `--binary-compression <BOOL>` | `true` | Activa o desactiva la compresión zstd para la salida `binary` |
| `--gecko-skip-idle` | desactivado | Omite los hilos inactivos en la salida Gecko |
| `--full-filenames` | desactivado | Muestra rutas de archivo completas en lugar de nombres base en la salida (útil para distinguir archivos con el mismo nombre en distintos paquetes) |
| `--label <KEY=VALUE>` | ninguno | Añade una etiqueta al perfil capturado. Repítela para añadir varias. |
| `--label-from-env <[LABEL=]ENV_VAR>` | ninguno | Añade una etiqueta cuyo valor se lee del entorno del proceso objetivo. `RANK` da a la etiqueta el nombre de la variable; `rank=SLURM_PROCID` la renombra. Las variables no definidas se omiten. Repítela para añadir varias. |

La salida de Pyroscope usa `http://127.0.0.1:4040` de forma predeterminada.

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--pyroscope-base-url <URL>` | `http://127.0.0.1:4040` | URL base del servidor; Chronon añade la ruta de envío |
| `--pyroscope-service-name <NAME>` | generado | Establece la etiqueta `service_name` |
| `--pyroscope-label <KEY=VALUE>` | ninguno | Añade una etiqueta estática; repítela para añadir varias |
| `--pyroscope-label-from-env <[LABEL=]ENV_VAR>` | ninguno | Lee una etiqueta del entorno del objetivo; repítela para añadir varias |
| `--pyroscope-tenant-id <TENANT>` | ninguno | Establece la cabecera de tenant `X-Scope-OrgID` |
| `--pyroscope-basic-auth <USER:PASSWORD>` | ninguno | Usa autenticación HTTP básica |
| `--pyroscope-bearer-token <TOKEN>` | ninguno | Usa autenticación con bearer token |
| `--pyroscope-header <KEY=VALUE>` | ninguno | Añade una cabecera HTTP; repítela para añadir varias |
| `--pyroscope-upload-interval <DURATION>` | `10s` | Establece el intervalo de la ventana de subida de pprof |
| `--pyroscope-upload-timeout <DURATION>` | `10s` | Establece el tiempo de espera de la subida HTTP |
| `--pyroscope-queue-size <N>` | `6` | Limita las ventanas de subida en cola; cuando la cola está llena se descarta la más antigua |
| `--pyroscope-max-retries <N>` | `3` | Establece los reintentos de subida por ventana |

Es preferible usar las variables de entorno de autenticación documentadas más abajo para que los secretos
no aparezcan en los listados de procesos.

!!! tip "Elige el formato de salida antes de ajustar la configuración de muestreo"

    Empieza eligiendo el flujo de trabajo de consumo (`flamegraph`, Gecko, Speedscope o captura binaria).
    Después ajusta `--rate`, `--duration` y el modo para ese flujo de trabajo.


### Metadatos de captura { #capture-metadata }

Cada perfil registra la marca de tiempo de la captura, el host, el usuario, el pid y la línea de comandos.
El usuario registrado es el propietario del proceso *objetivo*, por lo que las capturas con privilegios elevados
o entre usuarios identifican al usuario perfilado. Se deja sin definir cuando no se puede
resolver el propietario. `--label` y
`--label-from-env` añaden etiquetas clave/valor arbitrarias a lo anterior; si una clave se repite,
se conserva su último valor.

Las etiquetas se almacenan por proceso, así que al fusionar capturas de distintos ranks
cada una sigue siendo distinguible:

```bash
chronon run --label rank=0 -f binary -o rank0.chronon -- python train.py
chronon run --label rank=1 -f binary -o rank1.chronon -- python train.py
chronon replay --merge rank0.chronon rank1.chronon -f binary -o merged.chronon
```

Los metadatos se conservan en `chronon replay` y `chronon replay --merge`, y
`chronon replay` los muestra en la cabecera del perfil. El formato binario los guarda
por completo; los demás formatos los exponen donde su esquema lo permite (un subtítulo
del flamegraph, `meta` de Gecko, metadatos de Speedscope y anotaciones de Perfetto). La
API de Python los expone mediante `Profile.host`, `.user`, `.command_line`, `.labels`,
`.processes` y `.profiler_version`.

### Opciones de subprocesos { #subprocess-options }

Para conocer el comportamiento recursivo con procesos hijo y la nomenclatura de la salida, consulta
[Guía práctica: Perfilar subprocesos](how-to.md#how-to-profile-subprocesses).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--subprocesses` | desactivado | Rastrea y perfila todo el árbol de procesos bajo el objetivo, incluidos los procesos de Python iniciados mediante lanzadores que no son de Python. El muestreo normal escribe una salida por hijo; el modo perf incluye las muestras de los hijos en la misma salida. |
| `--merge` | desactivado | Fusiona un árbol de subprocesos en un único perfil final (requiere `--subprocesses`) |
| `--merge-downsample <N>` | desactivado | Conserva una de cada N muestras lógicas por proceso en la salida fusionada (requiere `--merge`) |
| `--poll-interval <DURATION>` | `500ms` | Frecuencia con la que se buscan nuevos procesos hijo. Acepta sufijos de unidad (`500ms`, `1s`); los números sin unidad son milisegundos. |
| `--startup-timeout <DURATION>` | `500ms` | Tiempo durante el que se consulta si el runtime de Python del objetivo ya es detectable. Acepta sufijos de unidad; los números sin unidad son milisegundos. |
| `--startup-method <METHOD>` | — | Se acepta y se ignora por compatibilidad; el arranque siempre consulta si Python está listo |


### Opciones del canal de control { #control-channel-options }

Para controlar en tiempo de ejecución sesiones de perfilado de larga duración, consulta
[Guía práctica: Usar el canal de control](how-to.md#how-to-use-the-control-channel-for-runtime-commands)
y [Conceptos: Canal de control en tiempo de ejecución](concepts.md#runtime-control-channel).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--control <SPEC>` | desactivado | Canal de control en tiempo de ejecución: `fifo:<path>` o `unix:<path>` |

El canal de control permite que procesos externos envíen comandos a una sesión de
perfilado en curso sin detener la recolección. Se admiten dos tipos de
transporte:

- **`fifo:<path>`**; crea una tubería con nombre (FIFO) para comandos sin
  respuesta (fire-and-forget). Escribe un comando en la tubería; Chronon lo lee y lo ejecuta.
  No se devuelve ninguna respuesta.
- **`unix:<path>`**; crea un socket de dominio Unix para una interacción de
  solicitud/respuesta. Envía un comando y recibe una respuesta estructurada de una línea
  (`ok <command> [detail]` o `err <command> <message>`).

Comandos admitidos:

| Comando | Descripción |
|---------|-------------|
| `snapshot` | Vuelca los datos actuales a disco con un nombre de archivo secuencial y continúa perfilando. Con `--subprocesses --merge`, se propaga a los descendientes y produce una única instantánea fusionada. |
| `stop` | Detiene el perfilado de forma ordenada |
| `enable` | Reanuda la recolección de muestras (después de un `disable` previo) |
| `disable` | Pausa la recolección de muestras; el perfilado continúa, pero las muestras se descartan |

Con `--subprocesses`, `snapshot`, `enable` y `disable` también se aplican a
los perfiladores de los workers. Los workers que se conectan mientras la recolección está en pausa empiezan con la recolección
desactivada. Las respuestas incluyen `+N subprocess` para los workers que confirmaron el
comando y un detalle `incomplete` si algún worker no estaba accesible. `stop`
termina la sesión y apaga todos los perfiladores de los workers.


### Opciones de diagnóstico { #diagnostic-options }

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--show-stats` | desactivado | Muestra estadísticas de errores detalladas después del perfilado |
| `--stats-format <FORMAT>` | `text` | Formato de `--show-stats`: `text` o `json` legible por máquina |
| `--quiet`, `-q` | desactivado | Suprime la salida de progreso, estado y resumen. Solo se siguen mostrando advertencias y errores. Tiene prioridad sobre `--show-stats`. Se propaga a los perfiladores de subprocesos cuando se usa `--subprocesses`. |

Los contadores de recuperación por puntero de marco informan de los pasos de recuperación exitosos, no de las muestras
fallidas. Su desglose por motivo identifica módulos ausentes o metadatos de desenrollado
inutilizables. Los problemas de desenrollado nativo se informan por separado; Framehop no empareja
los errores terminales de puntero de marco con los motivos de recuperación.

Usa `--quiet` en scripts y CI: las líneas de estado, los mensajes de conexión de cada
subproceso y el resumen final desaparecen, y solo quedan las advertencias y los
errores. Pasa `-o` para conocer de antemano la ruta de salida.


### Ejemplos { #examples }

=== "Investigación de latencia"

    ```bash
    chronon run --pid 12345 --mode wall --duration 60 --format gecko -o latency.gecko.json
    ```

=== "Investigación de syscalls bloqueadas"

    ```bash
    chronon run --pid 12345 --syscalls --duration 30 --format gecko -o blocked.gecko.json
    ```

=== "Investigación de puntos calientes de CPU"

    ```bash
    chronon run --pid 12345 --mode cpu --duration 30 --format flamegraph -o cpu.svg
    ```

=== "Fallo / análisis post mortem"

    ```bash
    chronon dump --core /tmp/core.12345 --native --lib-method auto
    ```

```bash
# Basic: profile a data pipeline, generate flamegraph
chronon run -- python3 pipeline.py

# Attach to a running Jupyter kernel for 60 seconds
chronon run --pid 12345 --duration 60

# CPU mode with hybrid stacks, output to Firefox Profiler
chronon run --pid 12345 --mode cpu --native --format gecko -o profile.gecko.json

# Profile at 10k samples/sec per captured thread for 30 seconds
chronon run --pid 12345 --rate 10k --duration 30

# Profile a module with arguments
chronon run -- python3 -m mypackage.etl --config pipeline.yaml

# Profile all subprocesses in a parallel ETL
chronon run --subprocesses -- python3 parallel_etl.py

# Profile a native binary
chronon run --native-only -- /usr/bin/myapp arg1 arg2

# GIL contention analysis on a training loop
chronon run --pid 12345 --mode gil --duration 60 --format gecko -o gil.gecko.json

# FIFO control channel (fire-and-forget commands)
chronon run --control fifo:/tmp/chronon-ctl -- python3 app.py
echo snapshot > /tmp/chronon-ctl
echo stop > /tmp/chronon-ctl

# Unix socket control channel (request/response)
chronon run --control unix:/tmp/chronon.sock -- python3 app.py
printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.001.svg
printf 'stop\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok stop
```


---


## `chronon dump` { #chronon-dump }

Captura una traza de pila puntual de un proceso en ejecución o de un archivo core. Los volcados
de pila de Python siempre incluyen todos los intérpretes.

```
chronon dump <PID> [OPTIONS]
chronon dump --pid <PID> [OPTIONS]
chronon dump --core <FILE> [OPTIONS]
```

### Selección del objetivo { #target-selection_1 }

Se requiere una de estas opciones:

| Opción | Descripción |
|--------|-------------|
| `<PID>` | ID del proceso que se va a volcar, como abreviatura posicional |
| `--pid <PID>`, `-p <PID>` | ID del proceso que se va a volcar (equivale al `<PID>` posicional) |
| `--core <FILE>`, `-c <FILE>` | Archivo core que se va a analizar (solo Linux) |


### Opciones de visualización { #display-options }

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--locals[=MODE]` | desactivado | Muestra las variables locales y los argumentos de los marcos de función; muestra las variables globales del módulo para los marcos de módulo de nivel superior bajo `Globals:`. `--locals` y `--locals=normal` emiten valores orientados al usuario y expanden los objetos de usuario a sus atributos; `--locals=verbose` también muestra los atributos dunder y la contabilidad interna de slots. |
| `--native` | desactivado | Incluye marcos nativos (C/C++/Rust) |
| `--native-only` | desactivado | Vuelca solo pilas nativas y omite la detección de Python |
| `--native-all-threads` | desactivado | Muestrea todos los hilos del sistema operativo, no solo los de Python (requiere `--native` o `--native-only`) |
| `--native-symbols <LEVEL>` | `full` | Nivel de detalle de los símbolos nativos: `dynsym` exportados por ELF, todas las `functions` disponibles o información de depuración `full`; los marcos sin resolver usan módulo+desplazamiento |
| `--with-gsym` | desactivado | Solo Linux. Genera en segundo plano los archivos GSYM que falten e implica `--native-symbols full`; los archivos GSYM existentes se leen sin esta opción |
| `--native-stack-size <BYTES>` | valor predeterminado del motor | Tamaño máximo de captura de la pila nativa en bytes (requiere `--native` o `--native-only`; máximo 16 MiB) |
| `--native-max-frames <FRAMES>` | valor predeterminado del motor | Número máximo de marcos nativos que se desenrollan antes de truncar (requiere `--native` o `--native-only`) |
| `--show-python-runtime` | desactivado | Muestra los marcos del runtime de Python (internos de libpython) en modo nativo |
| `--no-gc` | desactivado | Excluye los marcos de recolección de basura |
| `--no-source` | desactivado | No muestra el contexto de código fuente junto a los marcos |
| `--source-context <LINES>` | `0` | Líneas de código fuente que se muestran antes y después de la línea activa (`0` = solo la línea activa) |
| `--opcodes` | desactivado | Muestra los opcodes de bytecode de los marcos de Python |
| `--syscalls` | desactivado | Muestra la syscall de Linux en la que está bloqueado cada hilo y resuelve recursos y rutas cuando es posible. Solo procesos en ejecución. |
| `--show-importlib` | desactivado | Muestra la torre de arranque `_find_and_load_unlocked` sin procesar en lugar de los marcos sintéticos `<import foo.bar>` predeterminados. |
| `--blocking` | desactivado | Suspende los hilos durante el volcado para obtener instantáneas coherentes |

`--syscalls` lee las instantáneas de los hilos en ejecución bajo `/proc`. Los destinos de los descriptores
provienen de `/proc/<tid>/fd`, mientras que los argumentos de ruta requieren acceso a
`/proc/<pid>/mem`. La decodificación es de mejor esfuerzo: si no se puede leer un argumento,
Chronon muestra igualmente el nombre de la syscall y los argumentos que pudo resolver. Estas
consultas no son atómicas respecto a la instantánea de la syscall, así que un objetivo que reemplace
a la vez un descriptor o una ruta puede generar una condición de carrera con el recurso mostrado. La
instantánea de la syscall se toma inmediatamente después de recopilar la pila y supone que el
objetivo usa la misma ABI de syscalls de Linux que el binario de Chronon.


### Opciones de subprocesos { #subprocess-options_1 }

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--subprocesses` | desactivado | Vuelca también cada descendiente de `--pid`, un volcado de pila por proceso. De forma predeterminada solo se vuelcan los descendientes de Python; combínala con `--native` o `--native-only` para incluir procesos que no son de Python. No se puede combinar con `--core`. |

Un volcado es una única instantánea, así que `--subprocesses` recorre el
árbol de procesos del objetivo una sola vez (sin sondeo) y emite una línea de resumen `Subprocess dump:`
que indica cuántos descendientes se volcaron, cuántos se omitieron (desaparecieron
o no eran de Python) y cuántos no se pudieron conectar.

La cabecera de cada descendiente volcado incluye su linaje en gris. Los hermanos se
ordenan por PID y sus subárboles se mantienen juntos:

```text
● Stack dump for PID 63204 (child 5/10 of 63202; 1/2 of 63201; …; 1/1 of 62199)
```

El linaje empieza con el padre inmediato y termina en el PID solicitado.
En árboles profundos, Chronon muestra las dos relaciones más cercanas y la relación
con la raíz. Los procesos intermedios que no son de Python siguen apareciendo en el linaje
aunque se omitan sus propias pilas.

Como el objetivo de `--pid` se trata como la raíz del árbol con
`--subprocesses`, puede ser en sí mismo un proceso que no es de Python (un envoltorio de shell,
un supervisor, un lanzador); Chronon muestra una advertencia de una línea y continúa
el recorrido con los descendientes de Python que existan. Con `--native` o
`--native-only`, la raíz se vuelca de forma nativa como cualquier otro proceso
que no es de Python.


### Opciones de archivos core { #core-file-options }

Para configurar y solucionar problemas con los volcados core, consulta
[Guía práctica: Analizar un volcado core](how-to.md#how-to-analyze-a-core-dump).

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--lib-method <METHOD>` | `auto` | Método de descubrimiento de bibliotecas: `auto`, `rendezvous`, `nt-file` |


### Salida { #output }

El comando dump escribe en stdout. Para cada hilo, muestra:

- ID del hilo e indicadores de estado (GIL, CPU, ERR, WAIT, IDLE)
- Pila de llamadas completa con nombres de función, nombres de archivo y números de línea
- Contexto de código fuente con números de línea alrededor de cada marco (salvo con `--no-source`)
- Separación con líneas en blanco entre bloques de marcos
- Variables locales/argumentos de función y variables globales de módulos de nivel superior (con `--locals`)
- Opcodes de bytecode de los marcos de Python (con `--opcodes`)
- Syscalls bloqueantes y recursos resueltos (con `--syscalls`, solo Linux)


### Ejemplos { #examples_1 }

```bash
# Quick snapshot of a running process
chronon dump --pid 12345

# Show local variables and arguments for each frame
chronon dump --pid 12345 --locals

# Same, but include interpreter bookkeeping attributes (dunders, slots)
chronon dump --pid 12345 --locals=verbose

# With native frames
chronon dump --pid 12345 --native

# Native frames including libpython internals
chronon dump --pid 12345 --native --show-python-runtime

# Without source context (compact output)
chronon dump --pid 12345 --no-source

# Show more source context around each frame
chronon dump --pid 12345 --source-context 4

# Show bytecode opcodes in frame headers
chronon dump --pid 12345 --opcodes

# Show where threads are blocked in the kernel
chronon dump --pid 12345 --syscalls

# Dump the process and all its descendants (Python children only)
chronon dump --pid 12345 --subprocesses

# Dump the whole process tree, including non-Python children
chronon dump --pid 12345 --subprocesses --native-only

# Analyze a core dump
chronon dump --core /tmp/core.12345

# Core dump with hybrid stacks
chronon dump --core /tmp/core.12345 --native

# Core dump with local variables
chronon dump --core /tmp/core.12345 --locals

# Core dump with specific library discovery
chronon dump --core /tmp/core.12345 --lib-method nt-file
```


---


## `chronon replay` { #chronon-replay }

Reproduce un perfil binario en un formato de salida diferente. Esto te permite
capturar una vez con `--format binary` (lo más rápido y con la menor sobrecarga) y
generar varias visualizaciones más tarde sin volver a perfilar.

```
chronon replay <INPUT> [OPTIONS]
```


### Opciones { #options }

| Opción | Valor predeterminado | Descripción |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | Formato de salida: `flamegraph`, `binary`, `gecko`, `speedscope`, `chrometrace`, `stackcollapse`, `pprof` |
| `--output <FILE>`, `-o <FILE>` | automático | Ruta del archivo de salida |
| `--binary-compression <BOOL>` | `true` | Activa o desactiva zstd para la salida binaria, incluida la salida fusionada |
| `--opcodes` | desactivado | Inserta marcadores sintéticos de opcode por marco en la salida reproducida (requiere que el perfil original se haya capturado con `--opcodes`) |
| `--full-filenames` | desactivado | Muestra rutas de archivo completas en lugar de nombres base en la salida |
| `--hide-importlib` | desactivado | Elimina los marcos de arranque de importlib de la salida reproducida. Es útil cuando el binario se capturó con `--show-importlib`; con la captura predeterminada, los marcos de arranque ya no están y esta opción no tiene efecto. |
| `--merge` | desactivado | Fusiona varios perfiles de entrada en una sola salida; la admiten `binary`, `gecko`, `speedscope`, `chrometrace` y `pprof` |
| `--merge-downsample <N>` | desactivado | Conserva una de cada N muestras lógicas por proceso durante la fusión |

!!! note "Progreso y archivos intermedios"

    El progreso de la reproducción se escribe en **stderr** para que las canalizaciones que redirigen
    stdout a un archivo (p. ej., `chronon replay profile.bin -f stackcollapse > out.folded`)
    no se corrompan con la salida de la barra de progreso.

    Las reproducciones `gecko` y `speedscope` pueden crear un directorio auxiliar temporal `.d/`
    junto al archivo de salida mientras escriben registros en
    disco. El directorio se limpia automáticamente cuando termina
    la reproducción.


### Ejemplos { #examples_2 }

```bash
# Replay a binary profile as a flamegraph
chronon replay profile.bin -o profile.svg

# Replay to Firefox Profiler format
chronon replay profile.bin --format gecko -o profile.gecko.json

# Replay to Speedscope format
chronon replay profile.bin --format speedscope -o profile.speedscope.json

# Replay to standard pprof format
chronon replay profile.bin --format pprof -o profile.pb.gz

# Merge subprocess spools into another binary profile
chronon replay profile.*.bin --merge --format binary -o merged.bin

# Replay as collapsed stacks with synthetic opcode frames
chronon replay profile.bin --format stackcollapse --opcodes -o profile.folded
```


---


## Variables de entorno { #environment-variables }

| Variable | Descripción |
|----------|-------------|
| `RUST_LOG` | Nivel de log: `error`, `warn`, `info`, `debug`, `trace` |
| `DEBUGINFOD_URLS` | Lista separada por espacios de URL de servidores debuginfod para la resolución de símbolos |
| `CHRONON_DEBUG_DIRS` | Raíces separadas por dos puntos en las que buscar archivos GSYM auxiliares y archivos de depuración `.build-id` |
| `CHRONON_DEBUGINFOD_CACHE_DIR` | Directorio para almacenar en caché los archivos descargados de debuginfod |
| `CHRONON_GSYM_CACHE_DIR` | Sobrescribe la raíz de la caché de GSYM generados (valor predeterminado: el directorio de caché XDG) |
| `CHRONON_WITH_GSYM` | Establécela en `true` para generar en segundo plano los archivos GSYM que falten; los archivos existentes se leen en cualquier caso |
| `CHRONON_MEMORY_READER` | Lector de memoria de procesos en Linux: `process-vm-readv` (predeterminado) o `proc-mem`. Consulta [más abajo](#memory-reader) |
| `CHRONON_PYROSCOPE_BASIC_AUTH` | Credenciales de Pyroscope como `USER:PASSWORD` |
| `CHRONON_PYROSCOPE_BEARER_TOKEN` | Bearer token de Pyroscope |

### Lector de memoria { #memory-reader }

Chronon lee la memoria del objetivo con `process_vm_readv`, que agrupa muchas
lecturas dispersas en una sola syscall. En una máquina que casi se ha quedado sin
hugepages, esa syscall puede hacer que el kernel quite una página compartida a un
hijo creado con fork del objetivo en lugar de dividirla, lo que mata al hijo. Leer
mediante `/proc/<pid>/mem` evita este problema.

Establece `CHRONON_MEMORY_READER=proc-mem` si te encuentras con ese fallo o si perfilas
bajo presión de hugepages. No es el valor predeterminado porque la ruta de procfs emite
una lectura por región en lugar de agruparlas, lo que probablemente es más lento y no se ha
medido.

Si el kernel no tiene `process_vm_readv`, Chronon recurre a
`proc-mem` por sí solo.

## Consulta también { #see-also }

- [Tutorial](tutorial.md)
- [Guías prácticas](how-to.md)
- [Conceptos](concepts.md)
