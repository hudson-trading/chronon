# Conceptos { #concepts }

Lectura de contexto que ayuda a entender el resto. Esta página explica las ideas
detrás de las funciones de Chronon. No es un tutorial (consulta el [Tutorial](tutorial.md))
ni una referencia (consulta la [Referencia de la CLI](cli-reference.md)).


---


## Perfilado por muestreo (sampling) { #sampling-profiling }

El perfilado por muestreo construye una imagen del comportamiento del programa
capturando periódicamente instantáneas de la pila de llamadas. En lugar de
instrumentar cada llamada y retorno de función, el perfilador lee la pila de
llamadas a intervalos regulares para registrar qué código se está ejecutando.

Este enfoque se basa en un principio simple: las funciones que consumen un
tiempo significativo aparecen con frecuencia en las muestras recopiladas. Al
reunir miles de muestras durante una sesión de perfilado, Chronon construye una
estimación estadística precisa de dónde se invierte el tiempo. Cuantas más
muestras se recopilan, más precisa es esta estimación.

La principal ventaja del muestreo es que no requiere cooperación del
proceso objetivo. No hay decoradores que añadir, ni imports que incluir, ni
archivos de configuración que escribir. Apuntas Chronon a un proceso y obtienes
resultados. Esto lo hace práctico para sistemas en producción, donde modificar
la aplicación es poco práctico o arriesgado.


## Modos de perfilado y estado de los hilos { #profiling-modes-and-thread-state }

Chronon admite cinco modos de perfilado que controlan qué muestras se
registran. Cada modo responde a una pregunta distinta sobre el comportamiento
de tu programa, ya que filtra las muestras según el estado del hilo en el
momento de capturarlas.

El modo predeterminado es `wall`, que es la opción correcta en la mayoría de
los casos. Los demás modos son herramientas especializadas; úsalos cuando
tengas una hipótesis concreta que comprobar.

### Modo de tiempo real (wall-clock) { #wall-clock-mode }

El modo de tiempo real (`--mode wall`) registra todas las muestras sin importar
el estado del hilo. Las muestras se registran tanto si el hilo ejecuta código
Python como si está bloqueado en E/S, esperando un lock o durmiendo. El perfil
resultante muestra dónde se invierte el tiempo real, incluido el tiempo de espera.

Considera un programa que obtiene datos (E/S bloqueante) y luego los transforma
(trabajo de CPU). En modo wall, `fetch_data` con su sleep de 2 segundos domina
el perfil (~97 %), porque el modo de tiempo real mide el tiempo transcurrido, no
el tiempo de CPU. Esto es correcto: si te importa la latencia de extremo a
extremo, la espera realmente representa la mayor parte.

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_wall.svg"
          aria-label="Flamegraph del modo wall">
    <img src="../../images/modes_wall.svg" alt="Flamegraph del modo wall" />
  </object>
  <div class="caption">Modo wall: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

### Modo CPU { #cpu-mode }

El modo CPU (`--mode cpu`) registra muestras solo cuando el hilo se ejecuta
en un núcleo de CPU. Las muestras tomadas mientras el hilo duerme, está
bloqueado en E/S o espera se descartan.

Con el mismo programa de obtener y transformar, el modo CPU invierte la imagen:
`fetch_data` desaparece por completo (sleep saca al hilo de la CPU) y
`transform` ocupa el 100 % de las muestras de CPU. El número total de muestras
cae drásticamente, lo que refleja que el hilo estuvo en la CPU solo durante una
pequeña fracción de la ejecución.

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_cpu.svg"
          aria-label="Flamegraph del modo CPU">
    <img src="../../images/modes_cpu.svg" alt="Flamegraph del modo CPU" />
  </object>
  <div class="caption">Modo CPU: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

### Comparar perfiles wall y CPU { #comparing-wall-and-cpu-profiles }

Si una función destaca en **ambos** perfiles, wall y CPU, es un verdadero
punto caliente de cómputo. Optimiza el algoritmo o el código.

Si una función destaca en **wall pero no aparece en CPU**, está limitada por E/S.
Pasa la mayor parte del tiempo esperando. Optimizar la CPU no ayudará; considera
E/S asíncrona, pools de conexiones, caché o reducir el tiempo de espera.

### Modo GIL { #gil-mode }

El modo GIL (`--mode gil`) registra muestras solo cuando el hilo posee el
bloqueo global del intérprete (GIL) de Python. El GIL se mantiene mientras se
ejecuta bytecode de Python. Cuando Python llama a extensiones de C, el GIL
normalmente se libera durante el cómputo en C.

En programas multihilo, el modo GIL revela qué código impide que otros hilos
ejecuten bytecode de Python. Como solo un hilo puede poseer el GIL a la vez,
las funciones que dominan los perfiles en modo GIL están
monopolizando el intérprete.

Considera un programa que hace álgebra lineal con NumPy (libera el GIL
durante las llamadas a BLAS) y un bucle de agregación en Python puro (mantiene el GIL):

| Función | Modo CPU | Modo GIL |
|----------|----------|----------|
| `matrix_multiply` (NumPy) | **~80 %** | **~1 %** |
| `python_aggregation` (Python puro) | **~20 %** | **~99 %** |

`matrix_multiply` casi desaparece en modo GIL. Aunque usa ~80 % del
tiempo de CPU, NumPy libera el GIL durante el cómputo BLAS real.
`python_aggregation` mantiene el GIL durante prácticamente toda su ejecución,
lo que bloquea a todos los demás hilos de Python.

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_cpu.svg"
          aria-label="Flamegraph del modo CPU para la demo de GIL">
    <img src="../../images/gil_cpu.svg" alt="Flamegraph del modo CPU para la demo de GIL" />
  </object>
  <div class="caption">Modo CPU: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_gil.svg"
          aria-label="Flamegraph del modo GIL">
    <img src="../../images/gil_gil.svg" alt="Flamegraph del modo GIL" />
  </object>
  <div class="caption">Modo GIL: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

### Modo all { #all-mode }

El modo all (`--mode all`) captura todas las muestras (como el modo wall) y
además metadatos detallados sobre el estado de cada hilo: poseedor del GIL,
estado de CPU, estado inactivo y actividad de recolección de basura. Estos
datos adicionales son especialmente útiles con el formato de salida Gecko
(Firefox Profiler), que muestra las transiciones de estado como marcadores en
la línea de tiempo.

!!! note "Nota"

    `--format gecko` requiere el modo predeterminado `--mode wall` (o ningún
    flag `--mode`). Internamente, Chronon captura con el estado completo de
    hilos del modo `all` para que Firefox Profiler pueda mostrar las
    transiciones GIL/CPU/inactivo. Pasar un `--mode` explícito distinto de wall
    junto con `--format gecko` se rechaza con un diagnóstico; si necesitas
    filtrar por CPU/GIL/excepciones, elige otro formato.

### Modo exception { #exception-mode }

El modo exception (`--mode exception`) registra muestras solo cuando un hilo
tiene una excepción activa. Este modo requiere **Python 3.15**.

Las muestras se registran cuando una excepción se propaga hacia arriba en la
pila de llamadas (después de `raise` pero antes de capturarla), o cuando el
código se ejecuta dentro de un bloque `except`. Los bloques `finally` solo se
capturan cuando una excepción se propaga activamente a través de ellos.
### Elegir un modo { #choosing-a-mode }

| Pregunta que te haces | Modo |
|------------------------|------|
| ¿Dónde invierte el tiempo mi programa? | `wall` (predeterminado) |
| ¿Qué está usando realmente la CPU? | `cpu` |
| ¿Qué mantiene el GIL y bloquea a otros hilos? | `gil` |
| Necesito la imagen completa con todos los metadatos de los hilos | `all` |
| ¿Dónde cuestan más las excepciones? | `exception` |
| Veo pilas rotas (torn stacks) en mi perfil | añade `--blocking` |

Empieza con `wall`. Responde la pregunta más amplia y funciona en cualquier
situación. Cambia a un modo especializado cuando tengas una hipótesis concreta
que comprobar: "¿esta función está limitada por E/S o por CPU?" (compara wall con cpu)
o "¿esta extensión de C libera el GIL?" (compara cpu con gil).


## Flamegraphs { #flamegraphs }

Un flamegraph (flame graph) es una visualización de pilas de llamadas
muestreadas. Cada rectángulo representa una función. El **ancho** es
proporcional al número de muestras en las que esa función apareció en la pila;
más ancho significa más tiempo.

Los rectángulos se apilan verticalmente para mostrar la cadena de llamadas: el
rectángulo inferior es el punto de entrada (`<module>`), y cada rectángulo por
encima es una función llamada por la de abajo. El **borde superior** del gráfico
muestra las funciones que se estaban ejecutando directamente cuando se tomó cada
muestra; estos son tus puntos calientes.

- **Rectángulos anchos en la parte superior:** funciones que consumen tiempo de
  CPU significativo directamente. Son las primeras candidatas a optimizar.
- **Rectángulos anchos más abajo:** funciones que quizá no sean costosas por sí
  mismas, pero llaman a código costoso. Sigue la pila hacia arriba para
  encontrar el punto caliente real.
- **"Torres" estrechas:** cadenas de llamadas profundas que no consumen mucho
  tiempo total. Normalmente no vale la pena investigarlas.

El flamegraph es interactivo:

- **Pasa el cursor** para ver el nombre de la función, el archivo, el número de
  línea, el número de muestras y el porcentaje.
- **Haz clic** para ampliar un subárbol (haz clic en la barra inferior para reducir).
- **Busca** por nombre de función para filtrar los marcos coincidentes.

Los flamegraphs son el mejor punto de partida para la mayoría de las
investigaciones de rendimiento. No requieren herramientas adicionales, producen
un archivo autocontenido que puedes compartir con tu equipo y ofrecen una visión
general visual e intuitiva de dónde se invierte el tiempo.


## Formatos de salida { #output-formats }

Chronon produce salida en ocho formatos. Cada uno sirve a un flujo de análisis
distinto.

### Flamegraph { #flamegraph }

El formato predeterminado. Un SVG interactivo y autocontenido que se abre en
cualquier navegador web. Ideal para una primera búsqueda de puntos calientes y
para compartir resultados.

### Gecko (Firefox Profiler) { #gecko-firefox-profiler }

Salida JSON para [Firefox Profiler](https://profiler.firefox.com/).
Ofrece vistas de línea de tiempo que muestran cómo cambia el comportamiento,
árboles de llamadas con estadísticas por función, flamegraphs con herramientas
de filtrado y gráficos de marcadores para transiciones de estado GIL/CPU/GC.
Ideal para entender el comportamiento a lo largo del tiempo y la contención del
GIL en código multihilo.

### Speedscope { #speedscope }

Salida JSON para [Speedscope](https://www.speedscope.app/). Ofrece las vistas
Time Order (cronológica), Left Heavy (pilas agrupadas) y Sandwich
(llamadores y llamados de una función). Ideal cuando necesitas la vista
Sandwich o prefieres la interfaz de Speedscope.

### Binario { #binary }

Formato binario compacto con compresión zstd opcional. No se puede visualizar
directamente; está diseñado para una captura eficiente con una sobrecarga mínima
del perfilador. Ideal para entornos de producción y para archivar perfiles para
un análisis posterior. Reprodúcelo después con `chronon replay` para convertirlo
a cualquiera de los formatos visualizables.

### Traza de Perfetto { #perfetto-trace }

Salida protobuf en streaming para [Perfetto](https://ui.perfetto.dev/). Muestra
las muestras como una línea de tiempo de slices que puedes recorrer. Útil cuando
quieres inspeccionar relaciones temporales entre hilos o combinar las muestras
de Chronon con otros datos en Perfetto.

### Stackcollapse { #stackcollapse }

Formato de texto plano de "pilas colapsadas" que consumen el
[conjunto de herramientas FlameGraph](https://github.com/brendangregg/FlameGraph)
de Brendan Gregg y herramientas similares. Cada línea es una pila separada por
punto y coma con un número de muestras. Útil para enviar los datos a scripts de
análisis propios o a herramientas que esperan este formato de intercambio de facto.

### pprof { #pprof }

Salida protobuf pprof estándar comprimida con gzip para `go tool pprof`, Grafana
y otras herramientas compatibles con pprof. Chronon agrega las pilas idénticas
mientras muestrea, así que el uso de memoria depende de los marcos y pilas únicos,
no del número de muestras. El perfil registra tanto el número exacto de muestras
como el tiempo muestreado en nanosegundos, e incluye el archivo fuente y la línea
de cada marco simbolizado.

### Pyroscope { #pyroscope }

Envía ventanas pprof acotadas a un servidor Grafana Pyroscope durante la captura.
Ideal para el perfilado continuo o centralizado, donde un archivo local no es el
artefacto principal. Repite `--format` para combinarlo con una salida local, como
`-f flamegraph -f pyroscope`, sin muestrear el proceso objetivo dos veces.

### Elegir un formato { #choosing-a-format }

| Situación | Formato |
|-----------|--------|
| Primer vistazo a un problema de rendimiento | `flamegraph` |
| Compartir resultados con tu equipo | `flamegraph` |
| Entender el comportamiento a lo largo del tiempo | `gecko` |
| Contención del GIL en código multihilo | `gecko` |
| Llamadores y llamados de una función concreta | `speedscope` |
| Captura en producción, sobrecarga mínima | `binary` |
| Inspeccionar líneas de tiempo o combinar con otros datos de Perfetto | `chrometrace` |
| Scripts propios o pipelines del conjunto de herramientas FlameGraph | `stackcollapse` |
| Pipelines de análisis pprof existentes | `pprof` |
| Perfilado continuo o centralizado | `pyroscope` |

En caso de duda, usa el formato predeterminado `flamegraph`. Funciona en todas
partes y no requiere herramientas adicionales.


## Desenrollado de la pila nativa { #native-stack-unwinding }

De forma predeterminada, Chronon captura solo marcos de Python. Cuando una
función de Python llama a una extensión de C, el tiempo invertido en código C se
atribuye a la función de Python que hace la llamada. Normalmente esto es suficiente.

Cuando necesitas ver *dentro* de las extensiones de C, Chronon puede capturar
**pilas híbridas** que intercalan marcos de Python con marcos nativos (C/C++/Rust)
en una única traza unificada. Con `--native`, cada muestra captura tanto la pila
de llamadas a nivel de C (mediante desenrollado DWARF) como la cadena de marcos
de Python, y luego las fusiona. El perfilador identifica dónde aparece el bucle
de evaluación de bytecode de Python en la pila nativa y reemplaza esos marcos por
los marcos de Python correspondientes.

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_python_only.svg"
          aria-label="Flamegraph solo de Python">
    <img src="../../images/native_python_only.svg" alt="Flamegraph solo de Python" />
  </object>
  <div class="caption">Solo Python: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="Flamegraph híbrido con marcos de Python y nativos">
    <img src="../../images/native_hybrid.svg" alt="Flamegraph híbrido con marcos de Python y nativos" />
  </object>
  <div class="caption">Modo híbrido: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

Las pilas híbridas son valiosas cuando un flamegraph muestra una función de
Python que consume un tiempo significativo pero sospechas que el trabajo real
está en una extensión de C a la que llama, cuando quieres entender las
características de rendimiento de una extensión de C concreta, o cuando
investigas la sobrecarga del propio intérprete de Python.

La contrapartida es que el desenrollado nativo añade sobrecarga a cada muestra
(captura de registros, análisis de DWARF, resolución de símbolos). Para perfilar
Python puro, el modo predeterminado solo de Python es más rápido y produce una
salida más limpia.

Para detalles de implementación, consulta
[Internals: Native Stack Unwinding](../internals/native-unwinding.md) y
[Internals: Hybrid Merging](../internals/hybrid-merging.md).


## Inspección de variables locales { #local-variable-inspection }

El flag `chronon dump --locals` amplía el volcado de pila con los valores
de las variables locales y los argumentos de función de cada marco de Python.
Los valores se leen directamente de la memoria remota sin ejecutar código en el
proceso objetivo, lo que lo hace seguro para procesos en producción y volcados de memoria.

Los objetos grandes o muy anidados se truncan automáticamente, y las referencias
circulares se detectan y se anotan. Esto funciona tanto en procesos en ejecución
como en volcados de memoria.


## Muestreo bloqueante y no bloqueante { #blocking-vs-non-blocking-sampling }

De forma predeterminada, Chronon muestrea en modo no bloqueante. Esto mantiene
muy baja la sobrecarga en el proceso objetivo, pero puede producir ocasionalmente
**pilas rotas** (torn stacks): cadenas de marcos inconsistentes que aparecen
cuando los hilos cambian el estado de la pila a mitad de la lectura.

El modo bloqueante (`--blocking`) suspende los hilos en cada muestra, lee las
pilas y luego los reanuda. Esto elimina las pilas rotas, pero aumenta la
ralentización y normalmente reduce el número de muestras recopiladas por segundo.

Usa primero `--show-stats`. Si los errores `Incomplete walk` son pocos, quédate
con el modo no bloqueante predeterminado. Si son significativos para tu carga de
trabajo, cambia al modo bloqueante con una tasa moderada (`--rate 1k` o menos).

Para detalles de implementación sobre las pilas rotas y la mecánica de suspensión, consulta
[Internals: Blocking vs Non-blocking](../internals/blocking-mode.md).


## Orquestación de subprocesos { #subprocess-orchestration }

Para el muestreo normal, `--subprocesses` ejecuta un bucle de monitorización que
descubre los PID descendientes e inicia instancias hijas del perfilador para los
procesos elegibles. Los perfiladores hijos heredan las opciones de captura del
padre y escriben archivos de salida independientes.

En modo `--perf`, el perfilado de subprocesos usa en su lugar la herencia de
procesos hijos de perf, así que las muestras de los hijos se incluyen en la salida raíz.

Para el muestreo normal, cada subproceso obtiene su propio archivo de salida. El
nombre del archivo se deriva de la ruta de salida del padre insertando el PID del
hijo antes de la extensión (p. ej., `profile.svg` pasa a ser `profile.45678.svg`).

El flag `--poll-interval` controla con qué frecuencia Chronon busca nuevos
hijos. El valor predeterminado es 500 ms. Los valores más bajos detectan los
hijos antes, pero consumen más recursos.

Cuando el perfilado termina, Chronon envía `SIGINT` a todas las instancias hijas
del perfilador y espera hasta 30 segundos a que terminen de escribir su
salida.

Para todos los detalles de implementación, consulta
[Internals: Subprocess Tracking](../internals/subprocess-tracking.md).


## Análisis de volcados de memoria { #core-dump-analysis }

Cuando un proceso de Python falla, el sistema operativo puede escribir un
**volcado de memoria** (core dump): una instantánea de la memoria del proceso en
el momento del fallo. Chronon puede leer volcados de memoria y extraer trazas de
pila completas de Python, lo que permite depurar a posteriori sin un proceso en
ejecución. Esta función está disponible **solo en Linux**.

Se usa la misma ruta de código para los volcados de memoria y los procesos en
ejecución. Si Chronon puede perfilar un proceso en ejecución, puede analizar un
volcado de memoria de la misma versión de Python.

Para resolver símbolos en los volcados de memoria, Chronon debe encontrar las
bibliotecas compartidas que estaban cargadas cuando el proceso falló. El flag
`--lib-method` controla el descubrimiento de bibliotecas:

- **Rendezvous**: usa la estructura `r_debug` del enlazador dinámico para
  encontrar las bibliotecas cargadas. Funciona en la mayoría de los casos.
- **NT_FILE**: lee la nota `NT_FILE` del archivo core, que enumera los
  archivos mapeados en memoria. Es una alternativa cuando rendezvous falla.
- **Auto**: prueba ambos métodos (predeterminado).

Para los detalles internos del análisis de archivos core, el mapeo de memoria y
el descubrimiento de símbolos, consulta [Internals: Core Dumps](../internals/core-dumps.md).


## Compatibilidad de versiones de Python { #python-version-compatibility }

| Versión de Python | Estándar | Free-threaded |
|----------------|----------|---------------|
| 3.12           | Solo builds parcheadas | N/A    |
| 3.13           | Sí       | Sí            |
| 3.14           | Sí       | Sí            |
| 3.15          | Sí       | Sí            |

Chronon depende de la tabla de offsets de depuración en tiempo de ejecución de
CPython. CPython 3.12 upstream no publica la tabla completa que Chronon necesita,
así que solo funcionan las builds de 3.12 parcheadas por Chronon. Se admiten
CPython 3.13 upstream y versiones posteriores; las versiones anteriores no.

Python 3.15 introdujo un formato canónico de offsets de depuración. Chronon aún
valida y habilita explícitamente cada nueva versión menor de Python antes de
declarar compatibilidad.


## Canal de control en tiempo de ejecución { #runtime-control-channel }

El flag `--control` abre un canal lateral que permite a procesos externos
enviar comandos a una sesión de perfilado en curso sin interrumpir la
recopilación. Está pensado para sesiones de perfilado largas o indefinidas en
las que quieres tomar instantáneas bajo demanda, pausar y reanudar el muestreo,
o detener el perfilado de forma ordenada desde otro proceso.

Se admiten dos tipos de transporte:

- **FIFO** (`fifo:<path>`): una tubería con nombre para comandos sin respuesta.
  Escribes un comando en la tubería; Chronon lo lee y lo ejecuta. No se
  devuelve ninguna respuesta. Las FIFO son simples y funcionan con herramientas
  básicas de shell (`echo snapshot > /tmp/ctl`).

- **Socket Unix** (`unix:<path>`): un socket de dominio Unix para la
  interacción de petición/respuesta. El emisor escribe un comando y lee una
  respuesta de una línea: `ok <command> [detail]` en caso de éxito, `err <command>
  <message>` en caso de fallo. Esto es útil cuando necesitas confirmar que
  se escribió una instantánea o cuando creas herramientas que reaccionan a los
  resultados de los comandos.

El canal admite cuatro comandos: `snapshot` (vuelca los datos actuales a
disco y continúa el perfilado), `stop` (se detiene de forma ordenada), `enable`
(reanuda la recopilación) y `disable` (pausa la recopilación; las muestras se
descartan hasta que se vuelve a habilitar).

El comando `snapshot` es especialmente útil para la monitorización continua.
Cada instantánea captura todos los datos recopilados hasta el momento y los
escribe en un archivo secuenciado (p. ej., `profile.001.svg`, `profile.002.svg`).
El perfilado continúa sin interrupción después de cada instantánea, así que
obtienes puntos de control periódicos sin reiniciar la sesión.

Para ejemplos prácticos, consulta
[Guía práctica: usar el canal de control](how-to.md#how-to-use-the-control-channel-for-runtime-commands).
Para la referencia completa de flags, consulta
[Referencia de la CLI: opciones del canal de control](cli-reference.md#control-channel-options).

La API de Python ofrece la misma capacidad de instantáneas mediante
[`ProfileProcessJob.snapshot()`](../python-api/reference.md#chronon.types.ProfileProcessJob.snapshot),
que usa un canal interno en lugar de un transporte del sistema de archivos.


## Controlar la recopilación de muestras { #controlling-sample-collection }

Dos opciones controlan cuántos datos recopila Chronon, independientemente del formato.

### Tasa de muestreo { #sampling-rate }

`--rate` define con qué frecuencia se muestrea cada hilo capturado. El valor
se expresa en muestras por segundo por hilo y acepta sufijos abreviados
(`1k` para 1000, `10k` para 10 000, etc.), incluidos
decimales como `12.3k`. El valor predeterminado es `100` (100 muestras/s/hilo),
que ofrece una buena resolución estadística con poca sobrecarga para la mayoría
de las cargas de trabajo. Establécelo en `0` (o `max`) para la tasa máxima:
Chronon recopila tan rápido como puede, sin pausas entre pasadas de muestreo.

Un mayor número de muestras ofrece una resolución estadística más fina, lo que
importa cuando necesitas distinguir eventos que ocurren con pocos milisegundos
de diferencia. Las tasas más bajas reducen el uso de CPU del propio perfilador,
lo que importa cuando perfilas en la misma máquina que el proceso objetivo
y no quieres que el perfilador compita por los núcleos.

### Duración { #duration }

`--duration` define cuánto tiempo perfilar. Acepta sufijos de unidad
(`30`, `30s`, `1.5m`, `250ms`, `2h`) y los números sin unidad se interpretan
como segundos. El valor predeterminado es `0`, que significa:

- **Al lanzar un comando** (`run -- python3 pipeline.py`): perfila hasta que
  el proceso termina.
- **Al conectarse por PID** (`run --pid`): perfila hasta que pulses Ctrl+C.

Para la mayoría de los análisis de rendimiento, incluso unos pocos segundos a la
tasa predeterminada ofrecen muestras más que suficientes para identificar cuellos de botella.
