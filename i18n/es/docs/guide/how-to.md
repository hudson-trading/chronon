# Guías prácticas { #how-to-guides }

Estas son recetas prácticas para tareas de perfilado comunes. Cada sección muestra un
objetivo concreto, el comando y lo que sucede. Ve directamente a la que corresponda a tu
situación. A diferencia del [Tutorial](tutorial.md), que recorre un flujo
de trabajo completo de principio a fin, estas guías son independientes y puedes leerlas en cualquier orden.

Para la referencia completa de opciones, consulta [Referencia de la CLI](cli-reference.md).
Para conocer los conceptos en los que se basan estas recetas, consulta
[Conceptos](concepts.md).

---

## Cómo inspeccionar variables locales { #how-to-inspect-local-variables }

Estás depurando un proceso en ejecución o un volcado de memoria (core dump) y quieres ver qué
valores tienen las variables locales y los argumentos en el momento de la captura.

```bash
chronon dump --pid 12345 --locals
chronon dump --core /tmp/core.12345 --locals
```

Con `--locals`, cada marco (frame) de Python muestra sus argumentos y variables
locales en línea, con valores coloreados según su tipo (cadenas en verde,
números en amarillo, None/booleanos en magenta, contenedores en azul). Los
objetos de usuario se expanden en sus atributos (diccionarios de instancia, diccionarios de claves compartidas,
clases con slots recorridas a lo largo del MRO), de modo que una clase personalizada se muestra como
pares `attr=value` en lugar de un `<ClassName at 0x...>` opaco.
Los atributos dunder y los slots internos se ocultan por defecto, y el número de atributos
por objeto está limitado con un marcador de desbordamiento, para que una instancia con muchos atributos
no tape el resto del marco.

Cuando depuras el propio estado del intérprete (slots, dunders,
referencias internas), pasa `--locals=verbose` para quitar el filtro de dunders y
el límite de atributos visibles:

```bash
chronon dump --pid 12345 --locals=verbose
```

Las mismas cuotas de recorrido siguen aplicándose, así que la salida detallada se mantiene
acotada.

Los valores se leen directamente de la memoria remota sin ejecutar ningún código
en el proceso objetivo, por lo que `--locals` es seguro para procesos en producción y volcados
de memoria. Los objetos grandes o muy anidados se truncan automáticamente con
marcadores `...`, y las referencias circulares se muestran como `<recursion>`.

Para conocer los detalles de implementación sobre cómo se extraen y representan los valores, consulta
[Funcionamiento interno: inspección de variables locales](../internals/locals.md).

---

## Cómo perfilar en modo CPU { #how-to-profile-in-cpu-mode }

Tienes un programa que mezcla cálculo y E/S, y quieres centrarte
en los puntos críticos de cálculo sin que el ruido de la E/S enturbie la imagen.

El modo predeterminado (`--mode wall`) registra todas las muestras sin importar el estado
del hilo, lo que significa que `time.sleep()`, las esperas de red y la contención de locks
aparecen en el perfil. El modo CPU los filtra:

```bash
chronon run --mode cpu -- python3 pipeline.py
chronon run --mode cpu --pid 12345 --duration 30
```

El modo CPU descarta las muestras tomadas mientras el hilo está dormido o bloqueado
en E/S. El flamegraph resultante muestra solo el código que se estaba
ejecutando activamente en un núcleo de CPU cuando se tomó cada muestra.

El flujo de trabajo práctico es ejecutar ambos modos sobre el mismo programa y
compararlos. Si una función destaca en el perfil de tiempo real (wall-clock) pero está ausente
del perfil de CPU, está limitada por E/S: el tiempo se pasa esperando, no
calculando. Si una función aparece en ambos, es un punto crítico de cálculo
real y vale la pena optimizarla algorítmicamente. El número total de muestras
entre los perfiles wall y CPU es en sí mismo informativo: una caída grande te indica
que el programa está fuertemente limitado por E/S.

---

## Cómo identificar la contención del GIL { #how-to-identify-gil-contention }

Tienes un programa Python multihilo que no escala con el número
de hilos. Añadir más hilos no ha mejorado el rendimiento, o lo ha
empeorado. Sospechas que el GIL es el culpable.

El modo GIL registra muestras solo cuando el hilo tiene el bloqueo global
del intérprete (global interpreter lock) de Python:

```bash
chronon run --mode gil --pid 12345 --duration 60
```

Las funciones que dominan un perfil GIL monopolizan el intérprete
e impiden que otros hilos de Python se ejecuten. La técnica de diagnóstico
clave es comparar un perfil de CPU con un perfil GIL de la misma
carga de trabajo. Una función que destaca en modo CPU pero casi no aparece en
modo GIL libera el GIL durante su cálculo (esto es típico de
NumPy, OpenSSL y otras extensiones de C bien escritas). Una función que
destaca tanto en modo CPU como en modo GIL retiene el bloqueo del intérprete todo
el tiempo y bloquea a todos los demás hilos de Python mientras dura.

Para ver un ejemplo concreto que muestra `matrix_multiply` (NumPy, libera
el GIL) frente a `python_aggregation` (Python puro, retiene el GIL), con
flamegraphs lado a lado, consulta
[Conceptos: modos de perfilado y estado de los hilos](concepts.md#profiling-modes-and-thread-state).

Para el análisis del GIL más completo, combina el modo GIL con el formato de salida
Gecko, que añade marcadores en la línea de tiempo que muestran exactamente cuándo cada hilo
adquiere y libera el bloqueo:

```bash
chronon run --mode gil --duration 60 --format gecko -o gil.gecko.json --pid 12345
```

!!! warning "No interpretes el modo GIL como el coste total de CPU"

    El modo GIL responde a "quién tiene el bloqueo del intérprete", no a "quién consume
    CPU". Una función puede usar el 80 % del tiempo de CPU y retener el GIL solo durante
    el 1 % de él. Compara siempre los perfiles de CPU y GIL antes de
    decidir dónde invertir el esfuerzo de optimización.

---

## Cómo encontrar importaciones lentas { #how-to-find-slow-imports }

Estás perfilando un script con un arranque pesado. Chronon te muestra directamente la
importación lenta: por defecto, cada región de importlib se colapsa en
un único marco sintético `<import foo.bar>` que nombra el módulo que se está
cargando, y la torre de arranque (bootstrap) subyacente queda oculta.

```bash
chronon run -- python3 startup.py
```

Un `<import torch>` ancho en el flamegraph resultante te indica de inmediato
en qué se fue el tiempo de arranque, donde antes la misma carga de trabajo mostraba un
muro indistinguible de pilas `_find_and_load_unlocked` / `_gcd_import` /
`_call_with_frames_removed`.

Si necesitas recuperar la torre de arranque sin procesar, por ejemplo para depurar la
propia maquinaria de importación, pasa `--show-importlib`:

```bash
chronon run --show-importlib -- python3 startup.py
```

Si capturaste un binario con `--show-importlib` y más tarde decides que
quieres eliminar el ruido, `chronon replay --hide-importlib` lo filtra
en el momento de la reproducción:

```bash
chronon replay profile.bin --hide-importlib -o profile.svg
```

Con la captura predeterminada, los marcos de arranque ya no están, así que
`replay --hide-importlib` no tiene efecto en ese caso.

---

## Cómo encontrar puntos críticos en el manejo de excepciones { #how-to-find-exception-handling-hotspots }

_(Este modo requiere **Python 3.15** para leer el estado de excepción de cada hilo.)_

Sospechas que el manejo de excepciones cuesta más de lo que debería.
Quizá tu código usa excepciones para el control de flujo (como `StopIteration`
en iteradores, o `KeyError` para búsquedas en diccionarios), y quieres
medir la sobrecarga.

El modo de excepciones registra muestras solo cuando un hilo tiene una excepción
activa, ya sea durante la propagación (después de `raise` pero antes de ser
capturada) o dentro de un bloque `except` en el que la información de la excepción
sigue presente en el estado del hilo:

```bash
chronon run --mode exception --pid 12345 --duration 30
```

Las funciones que nunca lanzan excepciones desaparecen por completo del perfil. Lo que
queda es una imagen centrada en dónde pasa tu programa el tiempo manejando
excepciones. Esto es especialmente útil para encontrar costes ocultos en
patrones try/except que se disparan con frecuencia, o para entender qué
manejadores de excepciones son los más costosos.

---

## Cómo usar el modo bloqueante para obtener pilas coherentes { #how-to-use-blocking-mode-for-consistent-stacks }

Ves un número elevado de muestras fallidas en tus perfiles, o
`--show-stats` informa de un número significativo de errores `Incomplete walk`. Esto
ocurre porque el modo no bloqueante predeterminado de Chronon lee la memoria del
proceso objetivo mientras este sigue ejecutándose, y los hilos que cambian su
pila a mitad de la lectura producen cadenas de marcos rotas (incoherentes) que el
perfilador debe descartar. Esto puede ocurrir con cambios rápidos entre generadores, o en
código asíncrono.

El modo bloqueante suspende los hilos brevemente en cada muestra, lee la pila
y luego los reanuda:

```bash
chronon run --blocking --rate 1k -- python3 pipeline.py
```

Esto garantiza instantáneas coherentes a cambio de una mayor sobrecarga.
La contrapartida es sencilla: el modo no bloqueante es más rápido y tiene
un impacto casi nulo en el proceso objetivo, pero algunas muestras se descartarán.
El modo bloqueante conserva todas las muestras, pero pausa brevemente el proceso objetivo en cada
una.

Empieza con el modo no bloqueante (el predeterminado) y revisa `--show-stats`.
Si los errores `Incomplete walk` están por debajo de un pequeño porcentaje, el impacto
estadístico es despreciable y debes quedarte con el modo no bloqueante. Cambia al
modo bloqueante solo cuando esos errores sean significativos para tu carga de trabajo.

!!! warning

    Usa frecuencias de muestreo moderadas con el modo bloqueante (`--rate 1k` o
    menos). Con frecuencias muy altas, el proceso objetivo pasa más tiempo detenido que
    ejecutándose, lo que provoca una ralentización significativa. Empieza con `--rate 1k` y
    auméntala solo si necesitas una resolución más fina.

Para conocer todos los detalles técnicos sobre las pilas rotas y la mecánica de suspensión,
consulta [Funcionamiento interno: bloqueante frente a no bloqueante](../internals/blocking-mode.md).

---

## Cómo capturar pilas híbridas Python + nativas { #how-to-capture-hybrid-python-native-stacks }

Un flamegraph muestra una función de Python que consume la mayor parte del perfil, pero
sospechas que el trabajo real ocurre dentro de una extensión de C a la que llama.
El perfil predeterminado, solo de Python, se detiene en el envoltorio (wrapper) de Python.

Activa las pilas híbridas con `--native`:

```bash
chronon run --native -- python3 pipeline.py
chronon run --native --pid 12345
```

Con `--native`, cada muestra captura tanto la pila de llamadas a nivel de C (mediante
desenrollado DWARF) como la cadena de marcos de Python, y luego las fusiona en una
única traza unificada. El perfilador identifica dónde aparece en la pila nativa el bucle
de evaluación de bytecode de Python y sustituye esos marcos
por los marcos de Python correspondientes, conservando los marcos nativos de las extensiones
de C, las bibliotecas del sistema y el runtime de Python.

### Ejemplo { #example }

Considera un programa que hace álgebra lineal con NumPy: covarianza mediante multiplicación
de matrices y descomposición SVD, ambas respaldadas por las bibliotecas de C BLAS/LAPACK:

```python
# native_demo.py
import numpy as np

def simulate_returns(n_assets=1500, n_days=2000):
    """Generate random daily returns."""
    rng = np.random.default_rng(42)
    return rng.standard_normal((n_days, n_assets)) * 0.02

def compute_risk(returns):
    """Covariance + SVD - hits BLAS dgemm and LAPACK dgesdd."""
    cov = returns.T @ returns / len(returns)
    U, s, Vt = np.linalg.svd(cov)
    return s

if __name__ == "__main__":
    returns = simulate_returns()
    for _ in range(5):
        compute_risk(returns)
```

Sin `--native`, el flamegraph muestra solo funciones de Python. Puedes
ver que `compute_risk` domina, pero el flamegraph se detiene en el envoltorio de Python
`svd` de NumPy; no puedes ver lo que hace el código de C dentro de LAPACK.

```bash
chronon run -- python3 native_demo.py
```

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_python_only.svg"
          aria-label="Flamegraph solo de Python">
    <img src="../../images/native_python_only.svg" alt="Flamegraph solo de Python" />
  </object>
  <div class="caption">Solo Python - pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

Con `--native`, el flamegraph se desglosa en las rutinas reales de BLAS y
LAPACK: `dgemm_nn` (multiplicación de matrices), `dgesdd_` (descomposición
SVD), `dgebrd_` (reducción bidiagonal dentro de SVD) y
`dlange_` (cálculo de la norma de una matriz). Esto revela exactamente qué funciones de C
dentro de la extensión son costosas, el tipo de información que
resulta invisible sin pilas nativas.

```bash
chronon run --native -- python3 native_demo.py
```

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="Flamegraph híbrido con marcos de Python y nativos">
    <img src="../../images/native_hybrid.svg" alt="Flamegraph híbrido con marcos de Python y nativos" />
  </object>
  <div class="caption">Modo híbrido - pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

El desenrollado nativo añade sobrecarga a cada muestra (captura de registros, análisis
DWARF, resolución de símbolos). Para perfilar Python puro, el modo predeterminado
solo de Python es más rápido y produce una salida más limpia. Usa `--native`
cuando necesites específicamente ver dentro de extensiones compiladas, no como
opción predeterminada general.

!!! note

    Con la frecuencia de muestreo máxima, `--native` puede causar una ralentización de ~75 % en el
    perfilador (no en el proceso objetivo). Chronon avisa de ello y sugiere
    usar `--rate 100k` o menos.

---

## Cómo perfilar un binario que no es de Python { #how-to-profile-a-non-python-binary }

Quieres perfilar un ejecutable compilado (C, C++, Rust, Go) que
no es en absoluto un proceso de Python, o quieres pilas puramente a nivel de C sin
ninguna fusión de marcos de Python.

```bash
chronon run --native-only -- /usr/bin/myapp arg1 arg2
chronon run --native-only --pid 12345
```

La opción `--native-only` omite por completo la detección del runtime de Python y
perfila el proceso objetivo como un binario nativo simple. Captura trazas de pila a nivel de C
mediante desenrollado DWARF, exactamente como hace `--native` con la
parte nativa de las pilas híbridas, pero sin buscar marcos de Python
en absoluto. Esto funciona con cualquier ejecutable, no solo con procesos de Python.

---

## Cómo configurar los símbolos de depuración { #how-to-set-up-debug-symbols }

El perfilado nativo produce nombres de funciones como `dgemm_nn` y `dgesdd_`
solo cuando el binario objetivo y sus bibliotecas tienen símbolos de depuración
disponibles. Sin símbolos, los marcos nativos muestran direcciones hexadecimales sin procesar
en su lugar, que no son útiles para el análisis.

### Linux: archivos de depuración locales y debuginfod { #linux-local-debug-files-and-debuginfod }

Chronon resuelve los símbolos nativos usando varias fuentes, consultadas por
orden de prioridad:

**1. Archivos GSYM complementarios (sidecars).** En el modo `full`, Chronon mapea en memoria un archivo GSYM precompilado
cuando hay uno disponible. Coloca `app.gsym` junto a `app`, o instálalo bajo una raíz
de depuración en `.build-id/ab/cdef....gsym` o `<root>/<absolute/path/to/app>.gsym`.
Chronon comprueba el Build ID del GSYM con el del ELF cargado. Crea los archivos complementarios con
[`gsymtool`](https://github.com/pablogsal/gsym-rs):

```bash
gsymtool convert ./app -o ./app.gsym
```

Cuando falta el archivo, Chronon continúa con DWARF. Pasa `--with-gsym` (que
implica `--native-symbols full`) o define `CHRONON_WITH_GSYM=true` para generar en segundo plano los archivos que faltan. Un proceso hijo con
niceness 19 convierte un archivo cada vez, lo verifica y lo publica en la
caché del usuario. Los simbolizadores en ejecución buscan archivos nuevos entre lotes.

`CHRONON_GSYM_CACHE_DIR` selecciona la caché en tiempo de ejecución. Las compilaciones personalizadas pueden definir
`CHRONON_DEFAULT_GSYM_CACHE_DIR`. Sin ninguno de estos valores, Chronon usa
`$XDG_CACHE_HOME/chronon/gsym` (o `~/.cache/chronon/gsym`). Chronon busca
archivos complementarios existentes en las raíces de depuración, de forma independiente de la caché gestionada. Las entradas
existentes de la caché se leen incluso cuando la generación está desactivada.

**2. Directorios `.build-id` locales.** Si hay paquetes de información de depuración
instalados, Chronon los encuentra automáticamente comparando el Build ID
incrustado en cada binario. La ruta de búsqueda predeterminada es `/usr/lib/debug`.
Puedes sustituirla con la variable de entorno `CHRONON_DEBUG_DIRS`
(lista de directorios separados por dos puntos):

```bash
export CHRONON_DEBUG_DIRS="/opt/debug:/usr/lib/debug"
```

**3. Servidores debuginfod.** Si la variable de entorno `DEBUGINFOD_URLS`
está definida, Chronon consulta servidores remotos para obtener información de depuración de las bibliotecas
del sistema que no tienen archivos de depuración locales:

```bash
# Ubuntu / Debian
export DEBUGINFOD_URLS="https://debuginfod.ubuntu.com"

# Fedora / RHEL
export DEBUGINFOD_URLS="https://debuginfod.fedoraproject.org/"

# Arch Linux
export DEBUGINFOD_URLS="https://debuginfod.archlinux.org"
```

**4. Símbolos incrustados.** Como último recurso, Chronon usa los símbolos que queden
en el propio binario (normalmente `.dynsym` para las funciones exportadas).

Para tus propios binarios, compila con información de depuración (`-g` en
GCC/Clang) o conserva los archivos `.debug` junto a los binarios sin símbolos (stripped).

### macOS: paquetes dSYM { #macos-dsym-bundles }

En macOS, asegúrate de que los paquetes dSYM estén disponibles junto a tus binarios.
Xcode los genera automáticamente para las compilaciones de depuración.

---

## Cómo perfilar subprocesos { #how-to-profile-subprocesses }

Tu aplicación crea procesos hijos mediante `multiprocessing`,
`subprocess`, `concurrent.futures.ProcessPoolExecutor` u otro
mecanismo. Por defecto, Chronon perfila solo el proceso raíz. La opción
`--subprocesses` activa el descubrimiento y el perfilado automáticos de todo el
árbol de procesos.

```bash
chronon run --subprocesses -- python3 parallel_etl.py
chronon run --subprocesses --pid 12345
```

Cuando está activada, Chronon supervisa todo el árbol de procesos por debajo del proceso objetivo.
Cuando aparece un proceso de Python en cualquier punto del árbol, se lanza automáticamente una instancia
de Chronon independiente para perfilarlo. Los procesos intermedios no
tienen que ser de Python: también se encuentra un worker iniciado mediante un script de shell u otro
lanzador. Cada perfilador se ejecuta hasta que termina su propio proceso,
aunque el proceso padre que lo inició ya no exista.

En el modo `--perf`, `--subprocesses` usa la herencia de perf en lugar de lanzar
perfiladores de Chronon hijos. Las muestras de los procesos hijos se escriben en la misma salida
que las del proceso raíz.

### Ejemplo { #example_1 }

Un programa que crea cuatro procesos worker, cada uno haciendo cálculos con matrices:

```python
# subprocess_demo.py
from multiprocessing import Process
import numpy as np

def process_chunk(chunk_id):
    """Each worker does matrix math on its chunk."""
    rng = np.random.default_rng(chunk_id)
    data = rng.standard_normal((500_000, 10))
    data = (data - data.mean(axis=0)) / data.std(axis=0)
    cov = data.T @ data / len(data)
    np.linalg.eigh(cov)

if __name__ == "__main__":
    procs = [Process(target=process_chunk, args=(i,)) for i in range(4)]
    for p in procs:
        p.start()
    for p in procs:
        p.join()
```

```bash
chronon run --subprocesses -o profile.svg -- python3 subprocess_demo.py
```

```
● Running: python3 subprocess_demo.py
● Attaching to process 97585...
● Profiling (Ctrl-C to stop)...
● Subprocess tracking enabled (python attach; --mode wall; Python children only; grace 1.5s)
● Tracking subprocess 97586 -> profile.97586.svg
● Tracking subprocess 97587 -> profile.97587.svg
● Tracking subprocess 97588 -> profile.97588.svg
● Tracking subprocess 97589 -> profile.97589.svg

● Collected 182,807 samples in 0.4s
● Writing to profile.svg...
● profile.svg written successfully!
● Shutting down 4 subprocess profiler(s)...
● Subprocess shutdown complete
● Subprocess summary: 4 discovered, 4 attached, 0 exited before attach
```

Chronon descubre cada proceso hijo cuando se inicia y lanza un perfilador
para él. Cada hijo obtiene su propio archivo de salida con su PID en el
nombre. El flamegraph del proceso principal muestra el tiempo en el código de gestión
de multiprocessing, mientras que el flamegraph de cada worker muestra el tiempo en
`process_chunk`.

Con `chronon run --perf --subprocesses`, las muestras de los hijos se incluyen en
la salida del padre en lugar de en archivos separados por hijo. El modo perf usa
la herencia del kernel, por lo que `--poll-interval` no se aplica.

### Nombres de los archivos de salida { #output-file-naming }

El nombre del archivo se deriva de la ruta de salida del padre, con el
PID del hijo insertado antes de la extensión:

| Salida del padre | PID del hijo | Salida del hijo |
|---------------|-----------|--------------|
| `profile.svg` | 45678 | `profile.45678.svg` |
| `out.gecko.json` | 45678 | `out.45678.gecko.json` |
| (predeterminada) | 45678 | `profile.45678.svg` |

### Intervalo de sondeo { #poll-interval }

La opción `--poll-interval` controla con qué frecuencia Chronon busca
hijos nuevos. Acepta sufijos de unidad (`100ms`, `1s`); un número sin unidad
se interpreta como milisegundos:

```bash
chronon run --subprocesses --poll-interval 100ms -- python3 parallel_etl.py
```

El valor predeterminado es `500ms`. Los valores más bajos detectan los hijos antes, pero consumen
más recursos. Los valores más altos reducen la sobrecarga, pero pueden perder procesos
de vida muy corta.

Al usar `--native-only`, el seguimiento de subprocesos perfila todos los procesos
del árbol, sean o no de Python. En el modo predeterminado,
solo se perfilan los procesos de Python.

### Procesos cuyo padre ha terminado { #processes-whose-parent-has-exited }

Un lanzador puede iniciar un worker y terminar de inmediato
(`sh -c 'python3 worker.py &'`), dejando al worker sin padre dentro
del árbol. Chronon lo reconoce por el grupo de procesos que heredó
del árbol. De ello se derivan dos limitaciones:

- Un worker que además abandona el grupo de procesos (`setsid`,
  `start_new_session=True`) no se detecta.
- Cuando todos los comandos comparten un mismo grupo de procesos (un script, un trabajo de CI, el
  punto de entrada de un contenedor), puede capturarse un proceso no relacionado de ese grupo.

---

## Cómo etiquetar perfiles y distinguir capturas { #how-to-label-profiles-and-tell-captures-apart }

Usa etiquetas para distinguir capturas repetidas del mismo programa, incluidas
las capturas por worker fusionadas en un solo perfil.

Cada perfil ya registra automáticamente el host de captura, el usuario, el pid, la línea de comandos
y la marca de tiempo. Añade tus propias etiquetas encima con `--label`:

```bash
chronon run --label rank=0 --label job=nightly \
    -f binary -o rank0.chronon -- python train.py
```

Para obtener una etiqueta del entorno del proceso objetivo, usa `--label-from-env`.
Esto es útil para valores proporcionados por el planificador, como `SLURM_PROCID`. Un
nombre sin más reutiliza el nombre de la variable como etiqueta; `label=VAR` le da otro nombre.
Las variables que no están definidas en el proceso objetivo se omiten:

```bash
chronon run --label-from-env rank=SLURM_PROCID --label-from-env EXPERIMENT \
    -f binary -o worker.chronon -- python train.py
```

Si repites una clave, se conserva el último valor (`--label rank=0 --label rank=1` registra
`rank=1`), de modo que todos los formatos de salida coinciden en el significado de una etiqueta.

Las etiquetas se almacenan por proceso, así que una fusión conserva las etiquetas de cada rank:

```bash
chronon replay --merge rank0.chronon rank1.chronon -f binary -o merged.chronon
```

Inspecciona lo que registró un perfil con `chronon replay`, que imprime los
metadatos en su cabecera:

```bash
chronon replay rank0.chronon -f binary -o /dev/null
```

```
● Profile metadata
  ...
  Profiler: chronon 0.11.0
  Process: 40264
    Host: worker-07
    User: alice
    Command line: python train.py
    Label rank: 0
    Label job: nightly
```

Los metadatos se conservan al reproducir y al fusionar, y la API de Python
los expone mediante `Profile.host`, `.user`, `.command_line`, `.labels` y
`.processes`. Consulta
[Referencia de la CLI: metadatos de captura](cli-reference.md#capture-metadata).

---

## Cómo analizar un volcado de memoria { #how-to-analyze-a-core-dump }

Un proceso de Python se ha bloqueado y el sistema operativo ha escrito un volcado de memoria (core dump). Quieres
extraer las trazas de pila de Python para entender qué estaba haciendo el proceso
en el momento del fallo. Esto es depuración post mortem: el
proceso ya no existe, pero su imagen de memoria sobrevive.

Esta funcionalidad está disponible **solo en Linux**.

=== "Análisis rápido del volcado"

    ```bash
    chronon dump --core /path/to/core
    ```

=== "Análisis híbrido Python + nativo del fallo"

    ```bash
    chronon dump --core /path/to/core --native --lib-method auto
    ```

Chronon lee el archivo de volcado, localiza las estructuras del runtime de Python en
la imagen de memoria guardada y recorre las cadenas de marcos exactamente como lo haría
con un proceso en ejecución. La salida muestra trazas de pila completas de cada hilo,
con nombres de funciones, nombres de archivo y números de línea. Se usa la misma ruta de código
para los volcados de memoria y para los procesos en ejecución.

Añadir `--native` produce trazas híbridas Python + C, que muestran la
cadena de llamadas completa desde `main()` a través de las extensiones de C hasta Python. Esto
es especialmente útil para fallos en extensiones de C, donde la traza de Python
por sí sola puede no mostrar el punto real del fallo.

### Activar los volcados de memoria en tu sistema { #enabling-core-dumps-on-your-system }

La mayoría de los sistemas desactivan los volcados de memoria por defecto o limitan su tamaño. Para
activarlos:

```bash
# Remove the core file size limit
ulimit -c unlimited

# Configure where core dumps are written
echo "/tmp/core.%p" | sudo tee /proc/sys/kernel/core_pattern
```

Esto escribe los volcados de memoria en `/tmp/core.<PID>`.

### Capturar un volcado de un proceso en ejecución { #capturing-a-core-from-a-running-process }

No tienes que esperar a que se produzca un fallo. `gcore` captura la memoria de un
proceso en ejecución sin terminarlo:

```bash
gcore -o /tmp/core 12345
```

Esto crea `/tmp/core.12345` y deja el proceso 12345 en ejecución.
Es útil para capturar el estado de un proceso que se comporta mal pero que sigue
vivo.

### Descubrimiento de bibliotecas para la resolución de símbolos { #library-discovery-for-symbol-resolution }

Para resolver símbolos en los volcados de memoria, Chronon debe encontrar las bibliotecas compartidas
que estaban cargadas cuando el proceso falló. La opción `--lib-method`
controla qué método de descubrimiento se usa:

```bash
chronon dump --core /path/to/core --lib-method auto        # default: try both
chronon dump --core /path/to/core --lib-method rendezvous
chronon dump --core /path/to/core --lib-method nt-file
```

**Rendezvous** usa la estructura `r_debug` del enlazador dinámico para encontrar
las bibliotecas cargadas y funciona en la mayoría de los casos. **NT_FILE** lee la
nota `NT_FILE` del archivo de volcado, que enumera los archivos mapeados en memoria; es
una alternativa cuando rendezvous falla. **Auto** prueba ambos.

!!! tip "Estrategia de métodos alternativos"

    Usa `auto` primero. Si la simbolización nativa está incompleta, vuelve a intentarlo con
    `rendezvous` explícito y luego con `nt-file`, y quédate con la ejecución que
    resuelva más marcos.

### Consideraciones prácticas { #practical-considerations }

Conserva los binarios originales. El análisis de volcados de memoria funciona mejor cuando los
binarios y las bibliotecas compartidas exactos del fallo están disponibles en la
máquina de análisis. Si el volcado se generó en otra máquina, copia
el binario de Python y los archivos `.so` relevantes junto a él.

Los símbolos de depuración importan para los marcos nativos. Sin símbolos, los marcos nativos
muestran direcciones sin procesar. Los marcos de Python siempre se resuelven a partir de los
metadatos propios del intérprete, así que funcionan incluso sin símbolos de depuración.

Los volcados de memoria pueden ser grandes. Un proceso de Python con muchos datos en
memoria puede producir archivos de volcado de varios gigabytes. Usa `gcore` para una captura
dirigida en lugar de activar los volcados de memoria en todo el sistema.

Puedes combinar el análisis de volcados de memoria con el perfilado en vivo. Si un proceso
falla de forma intermitente, usa el perfilado en vivo de Chronon (`run`) para
entender su comportamiento normal y luego `dump --core` para entender el
fallo. La misma herramienta, el mismo formato de salida, el mismo modelo mental.

---

## Cómo generar salida para Firefox Profiler { #how-to-output-to-firefox-profiler }

Necesitas un análisis más rico que el que ofrece un flamegraph estático: una línea de tiempo
que muestre cómo cambia el comportamiento a lo largo de la sesión de perfilado, vistas por hilo,
marcadores de estado de GIL/CPU o un árbol de llamadas interactivo.

```bash
chronon run --format gecko -o profile.gecko.json -- python3 pipeline.py
```

```
● Collected 522,810 samples in 2.0s
● Writing to profile.gecko.json...
Gecko profile written to profile.gecko.json
Open in Firefox Profiler: https://profiler.firefox.com/
```

Para ver la salida, abre
[profiler.firefox.com](https://profiler.firefox.com/) en tu navegador y
carga el archivo JSON. El perfilador se ejecuta completamente en el cliente; tus datos
nunca salen de tu máquina.

Firefox Profiler ofrece una línea de tiempo con marcadores de colores que muestran
las transiciones de estado del GIL, la actividad de CPU y la recolección de basura. Puedes
seleccionar un intervalo de tiempo para analizar solo esa parte. También ofrece una vista de
árbol de llamadas, una vista de flamegraph y un gráfico de marcadores que muestra marcadores
de intervalo para GIL retenido/liberado, CPU activa/inactiva y actividad del GC.

!!! tip

    Usa `--gecko-skip-idle` para excluir de la salida los hilos inactivos.
    Así se obtienen archivos más pequeños y visualizaciones más limpias para procesos
    con muchos hilos inactivos (servidores web, grupos de hilos).

!!! note

    Al usar el formato Gecko, Chronon captura automáticamente los metadatos completos de estado
    de los hilos (GIL, CPU, GC) independientemente del valor de `--mode`,
    porque Firefox Profiler se beneficia de la imagen completa.

---

## Cómo generar salida para Speedscope { #how-to-output-to-speedscope }

Quieres la vista Sandwich (llamadores y llamados de una función concreta),
o prefieres la interfaz de Speedscope y su vista Time Order para
entender patrones de ejecución que los flamegraphs colapsan.

```bash
chronon run --format speedscope -o profile.speedscope.json -- python3 pipeline.py
```

Abre el resultado en [Speedscope](https://www.speedscope.app/) o
instala Speedscope localmente. Al igual que Firefox Profiler, se ejecuta
en el cliente.

Speedscope ofrece tres vistas. **Time Order** muestra las llamadas a funciones en
orden cronológico, útil para detectar patrones y fases. **Left
Heavy** agrupa las pilas idénticas como un flamegraph, adecuado para
encontrar puntos críticos. **Sandwich** te permite seleccionar una función y ver tanto
sus llamadores como sus llamados, útil para entender cómo se usa una función
en distintos puntos de llamada.

---

## Cómo capturar perfiles binarios para analizarlos más tarde { #how-to-capture-binary-profiles-for-later-analysis }

Estás perfilando en producción y quieres minimizar la sobrecarga, o
quieres recopilar un único perfil y luego generar varios formatos de salida
a partir de él sin volver a perfilar.

```bash
chronon run --format binary -o profile.bin -- python3 pipeline.py
```

Los archivos binarios no se pueden ver directamente. Su propósito es una captura
eficiente: el bucle de muestreo se ejecuta más rápido porque no se construyen estructuras de datos
de visualización durante el perfilado. El formato binario usa compresión delta
para las marcas de tiempo y las tablas de cadenas/marcos, y la compresión zstd
se aplica por defecto.

Esto hace que el formato binario sea ideal para entornos de producción en los que
quieres minimizar la sobrecarga del perfilador, para archivar perfiles para un análisis
posterior y para flujos de trabajo en los que quieres generar tanto un flamegraph
como un perfil Gecko a partir de la misma captura. Para desactivar la compresión, pasa
`--binary-compression false`.

Para convertir más tarde un perfil binario capturado a cualquier otro formato, usa
`chronon replay`:

```bash
# Render the same capture into multiple visualizations
chronon replay profile.bin -o profile.svg
chronon replay profile.bin --format gecko       -o profile.gecko.json
chronon replay profile.bin --format speedscope  -o profile.speedscope.json
chronon replay profile.bin --format stackcollapse -o profile.folded
```

El progreso de la reproducción se escribe en **stderr**, así que puedes redirigir stdout a un
archivo o a otra herramienta sin corromper la salida. Pasa
`--full-filenames` para conservar las rutas completas en lugar de los nombres base en la
salida generada, lo que ayuda cuando varios módulos comparten el mismo nombre de
archivo en distintos paquetes.

---

## Cómo configurar los permisos de la plataforma { #how-to-set-up-platform-permissions }

Chronon lee la memoria del proceso objetivo para capturar trazas de pila. Esto
requiere permisos elevados en la mayoría de los sistemas operativos. Los permisos para
conectarse (attach) son el problema de configuración más común; si Chronon no puede
conectarse, es casi seguro que el sistema operativo lo está bloqueando.

### Linux { #linux }

Chronon usa `process_vm_readv` y `ptrace` para leer la memoria del proceso
objetivo. El ámbito de ptrace de Yama predeterminado, 1, restringe el rastreo
a los procesos padre únicamente, lo que significa que Chronon no puede conectarse a procesos
arbitrarios por defecto.

El modo perf (`chronon run --perf`) usa eventos de perf de Linux en lugar del
muestreo con ptrace. Normalmente necesita `kernel.perf_event_paranoid=-1`, root
o CAP_PERFMON, y también puede verse limitado por el presupuesto de memoria bloqueada del búfer
circular de perf (`kernel.perf_event_mlock_kb`) o por un valor de
`--native-stack-size` demasiado grande. Si solo se deniegan las pilas del kernel, pasa
`--kernel false` para recopilar las pilas de espacio de usuario.

La solución más rápida es relajar el ámbito de ptrace para el arranque actual:

```bash
echo 0 | sudo tee /proc/sys/kernel/yama/ptrace_scope
```

Esto permite que cualquier proceso rastree cualquier otro proceso del mismo
usuario. En sistemas compartidos en los que esto resulta demasiado permisivo, concede
`CAP_SYS_PTRACE` al binario de Chronon en su lugar:

```bash
sudo setcap cap_sys_ptrace=ep $(which chronon)
```

También puedes ejecutar Chronon como root, lo que evita todas las restricciones de ptrace.

### macOS { #macos }

Chronon usa `task_for_pid()` para acceder al proceso objetivo. Esto
requiere ejecutarlo como root, tener el entitlement
`com.apple.security.cs.debugger` en el binario o ajustar
System Integrity Protection (no recomendado).

El método más sencillo es ejecutarlo con `sudo`:

```bash
sudo chronon run --pid 12345
```

En macOS, detén el perfilado nativo con Ctrl-C o SIGTERM. Si Chronon recibe
SIGKILL mientras un hilo del proceso objetivo está suspendido, Mach no libera el contador
de suspensión de ese hilo cuando Chronon termina, y el hilo puede quedarse detenido.

---

## Cómo usar el canal de control para comandos en tiempo de ejecución { #how-to-use-the-control-channel-for-runtime-commands }

Sabes que vas a tener una sesión de perfilado larga y quieres interactuar
con ella sin detener la recopilación: tomar instantáneas en un momento dado, pausar/reanudar
el muestreo o detenerla de forma ordenada desde otra terminal.

La opción `--control` prepara un canal que acepta comandos de procesos
externos mientras el perfilado continúa sin interrupciones.

### Enviar y olvidar con FIFO { #fire-and-forget-with-fifos }

Una tubería con nombre (FIFO) es la opción más sencilla. Escribe un comando; Chronon
lo lee y lo ejecuta. No se devuelve ninguna respuesta.

```bash
chronon run --control fifo:/tmp/chronon-ctl -- python3 app.py
```

Desde otra terminal:

```bash
# Take a snapshot (writes current data to a sequenced file)
echo snapshot > /tmp/chronon-ctl

# Pause collection (profiling continues, samples discarded)
echo disable > /tmp/chronon-ctl

# Resume collection
echo enable > /tmp/chronon-ctl

# Stop profiling gracefully
echo stop > /tmp/chronon-ctl
```

Las FIFO son ideales para flujos de trabajo con scripts en los que no necesitas
confirmación de que el comando se ha ejecutado correctamente.

### Petición/respuesta con sockets Unix { #requestresponse-with-unix-sockets }

Un socket de dominio Unix proporciona respuestas estructuradas para que el emisor sepa
si un comando se ha ejecutado correctamente y pueda leer el resultado:

```bash
chronon run --control unix:/tmp/chronon.sock -- python3 app.py
```

Desde otra terminal:

```bash
printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.001.svg

printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.002.svg

printf 'stop\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok stop
```

Las respuestas siguen un formato sencillo: `ok <command> [detail]` en caso de éxito,
`err <command> <message>` en caso de error.

### Comandos admitidos { #supported-commands }

| Comando | Descripción |
|---------|-------------|
| `snapshot` | Vuelca los datos actuales a disco con un nombre de archivo secuencial y continúa el perfilado |
| `stop` | Detiene el perfilado de forma ordenada |
| `enable` | Reanuda la recopilación de muestras (tras un `disable` previo) |
| `disable` | Pausa la recopilación de muestras; las muestras se descartan hasta `enable` |

Cuando `--subprocesses` está activado, envía los comandos al canal de control raíz.
Las instantáneas, la pausa y la reanudación se aplican a todos los perfiladores de workers conectados. Un worker
que se conecta durante una pausa empieza en pausa. Con `--merge`, una instantánea combina
los datos de los workers en un único archivo de salida; en caso contrario, cada worker escribe su propia
instantánea. Las respuestas indican cuántos workers confirmaron el comando e
identifican las difusiones incompletas. `stop` cierra toda la sesión de perfilado.

### Nombres de los archivos de instantánea { #snapshot-file-naming }

Los archivos de instantánea se nombran de forma secuencial a partir de la ruta de salida:

| Ruta de salida | Instantánea 1 | Instantánea 2 |
|-------------|------------|------------|
| `profile.svg` | `profile.001.svg` | `profile.002.svg` |
| `out.gecko.json` | `out.001.gecko.json` | `out.002.gecko.json` |

Cada instantánea captura todos los datos recopilados hasta ese momento. El perfilado
continúa después de la instantánea, así que las instantáneas siguientes contienen
progresivamente más datos.

!!! tip

    Combina `--control` con `--duration 0` (el valor predeterminado) para un
    perfilado indefinido que detienes explícitamente mediante el canal
    de control. Esto es útil para la supervisión en producción, cuando quieres
    capturar instantáneas bajo demanda en lugar de según un calendario fijo.

---

## Cómo solucionar fallos de perfilado { #how-to-troubleshoot-profiling-failures }

Algo ha ido mal: cero muestras, errores de permisos, flamegraphs
vacíos o tasas de fallo inesperadamente altas. Empieza activando el
registro detallado, que imprime información de diagnóstico detallada sobre
cada paso del proceso de perfilado:

```bash
RUST_LOG=debug chronon run --pid 12345
```

**"Permission denied"** significa que el sistema operativo está bloqueando el acceso. Para el
muestreo normal, esto suele indicar restricciones de ptrace; con `--perf` suele
indicar permisos de perf de Linux, como `kernel.perf_event_paranoid`,
CAP_PERFMON o el presupuesto de memoria bloqueada de perf. Consulta
[Cómo configurar los permisos de la plataforma](#how-to-set-up-platform-permissions)
más arriba para la solución definitiva.

**"Chronon couldn't start `<program>`"** significa que no se pudo ejecutar el
comando objetivo. Corrige la ruta del comando, el bit de ejecución o el entorno;
no se trata de un fallo de permisos de perf o de ptrace de Linux.

**"Could not find Python runtime"** significa que el proceso objetivo no es CPython
3.13+ oficial, es un proceso de CPython 3.12 sin parche, o el runtime aún no se ha inicializado.
Si estás
perfilando un script mediante `run --`, Chronon espera a la inicialización
automáticamente. Si te conectas por PID, puede que el proceso objetivo ejecute
una versión de Python antigua que Chronon no admite.

**Sin muestras / sin salida** significa que Chronon no produjo muestras de salida
reproducibles. Elimina la salida obsoleta de esa ruta en lugar de dejar un perfil
antiguo. Prueba con una duración mayor, una frecuencia menor, o perfila mientras
el proceso objetivo está activo. Con `--perf`, esto puede significar que el proceso objetivo estuvo inactivo,
dormido o bloqueado durante toda la ejecución, porque perf solo muestrea tiempo de CPU.
También puede significar que se registraron eventos de perf pero las pilas se filtraron
o truncaron; vuelve a intentarlo con `--show-stats`, comprueba la compatibilidad de Python con perf para
los procesos a los que te conectas o reduce `--native-stack-size`.

**Un número elevado de muestras fallidas** es normal en programas con recursión profunda,
cambios rápidos entre generadores/corrutinas o mucho código asyncio. El perfilador
lee las pilas mientras el proceso objetivo se ejecuta y descarta las lecturas incoherentes. Usa
`--show-stats` para ver un desglose detallado de los errores. Si los errores `Incomplete walk`
son significativos para tu carga de trabajo, cambia al modo bloqueante (consulta
[Cómo usar el modo bloqueante](#how-to-use-blocking-mode-for-consistent-stacks)),
que elimina las pilas rotas a cambio de una sobrecarga ligeramente mayor.
