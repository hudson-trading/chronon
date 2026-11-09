# Tutorial { #tutorial }

Un recorrido práctico de principio a fin. Instalarás Chronon,
perfilarás un programa real, leerás el flamegraph, probarás el modo CPU, te conectarás a
un proceso en ejecución, obtendrás un volcado de pila y elegirás un formato de salida.
Empieza aquí si nunca has usado Chronon.

!!! info "Requisitos previos"

    Una terminal y CPython 3.13+ oficial, o una compilación de CPython 3.12
    con los parches de Chronon. En Linux, asegúrate de tener permisos de ptrace; consulta
    [Cómo configurar los permisos de la plataforma](how-to.md#how-to-set-up-platform-permissions).


## Instalación { #installation }

Descarga un archivo precompilado desde [GitHub Releases](https://github.com/hudson-trading/chronon/releases)
o compila Chronon desde el [repositorio de GitHub](https://github.com/hudson-trading/chronon)
como se describe en el README del proyecto. Hay archivos de versión disponibles para Linux x86-64
y Arm64, y para macOS en Apple Silicon. Asegúrate de que el binario `chronon`
resultante esté en tu `PATH`.

Verifica la instalación:

```bash
chronon --help
```

Si este comando imprime el texto de ayuda, ya has superado la mitad de la depuración.


## Tu primer perfil { #your-first-profile }

Crea un pipeline de procesamiento de señales que genere, suavice y analice
datos:

```python
# first_profile.py
import numpy as np

def generate_signal(n=10_000_000):
    """Create a noisy composite signal."""
    rng = np.random.default_rng(42)
    t = np.linspace(0, 100, n)
    return np.sin(2 * np.pi * t) + rng.standard_normal(n) * 0.5

def smooth(signal, window=500):
    """Moving-average filter via convolution."""
    kernel = np.ones(window) / window
    return np.convolve(signal, kernel, mode="same")

def compute_spectrum(signal):
    """FFT power spectrum."""
    fft = np.fft.rfft(signal)
    return np.abs(fft) ** 2

def run_analysis():
    signal = generate_signal()
    cleaned = smooth(signal)
    spectrum = compute_spectrum(cleaned)
    return spectrum

if __name__ == "__main__":
    for _ in range(3):
        run_analysis()
```

Perfílalo:

=== "Lanzar un comando (lo más común)"

    ```bash
    chronon run -- python3 first_profile.py
    ```

=== "Conectarse a un proceso existente"

    ```bash
    chronon run --pid 12345 --duration 30
    ```

Sin cambios en el código, sin decoradores, sin sacrificios rituales.

Chronon lanza el script, se conecta a él y empieza el muestreo (sampling):

```
● Running: python3 first_profile.py
● Attaching to process 97543...
● Profiling (Ctrl-C to stop)...

● Collected 7,010 samples in 1.5s
● Writing to profile.97543.svg...
● profile.97543.svg written successfully!
```

La salida te indica:

- Se capturaron **7,010 muestras**: instantáneas de la pila de llamadas.
- El resultado es un flamegraph en SVG.

Pasa `--show-stats` para obtener una línea final más completa que también informa del total
de intentos de muestreo, el número de muestras fallidas y el porcentaje de fallos,
además de un desglose por tipo de error.

!!! tip "Comprobación rápida"

    Una primera ejecución correcta debe mostrar: mensajes de conexión/inicio, un número de
    muestras distinto de cero y un archivo de salida escrito.
    Si el número de muestras es cercano a cero, aumenta el tiempo de ejecución o perfila durante un periodo de trabajo activo.


## Cómo leer el flamegraph { #reading-the-flamegraph }

Abre el SVG en tu navegador. Verás rectángulos anidados que representan
la pila de llamadas, con un ancho proporcional al número de muestras:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/getting_started.svg"
          aria-label="Flamegraph de introducción">
    <img src="../../images/getting_started.svg" alt="Flamegraph de introducción" />
  </object>
  <div class="caption">Introducción: pasa el cursor para inspeccionar, haz clic para ampliar, Ctrl+F para buscar</div>
</div>

En este ejemplo, `generate_signal`, `smooth` y `compute_spectrum`
representan cada una una parte significativa de las muestras. El ancho de un rectángulo
indica cuánto tiempo consumió esa función (directamente o a través de las funciones
que llamó).

Puedes:

- **Pasar el cursor** sobre un rectángulo para ver el nombre de la función, el archivo, el número de línea y
  el número de muestras.
- **Hacer clic** para ampliar ese subárbol.
- **Buscar** una función por su nombre.

Para una explicación más detallada de la anatomía de un flamegraph, consulta
[Conceptos: Flamegraphs](concepts.md#flamegraphs).


## Probar el modo CPU { #trying-cpu-mode }

De forma predeterminada, Chronon usa el **modo de tiempo real (wall-clock)**, que registra cada muestra
independientemente del estado del hilo. Para centrarte solo en los puntos críticos de CPU, usa el modo CPU:

```bash
chronon run --mode cpu -- python3 first_profile.py
```

El modo wall muestra a dónde va el tiempo transcurrido (incluidas las esperas de E/S y las pausas).
El modo CPU muestra dónde se consumen realmente los ciclos de CPU, con todo el tiempo inactivo
filtrado.

Si una función destaca tanto en el perfil wall como en el de CPU, es un verdadero
punto crítico de cómputo. Si destaca en wall pero no aparece en CPU, está
limitada por E/S. Consulta [Conceptos: Modos de perfilado y estado del hilo](concepts.md#profiling-modes-and-thread-state)
para ver el panorama completo.


## Conectarse a un proceso en ejecución { #attaching-to-a-running-process }

Si ya tienes un proceso de Python en ejecución (un trabajo ETL de larga duración,
un kernel de Jupyter, un bucle de entrenamiento), puedes conectarte a él por PID sin
reiniciarlo:

```bash
chronon run --pid 12345 --duration 30
```

Esto recopila muestras durante 30 segundos y luego escribe un flamegraph. El proceso
objetivo no sabe que se está perfilando y sigue ejecutándose a máxima velocidad.

Pulsa Ctrl+C en cualquier momento para detenerlo antes; Chronon finalizará la salida
con las muestras que haya recopilado.

Tu proceso sobrevive. Tu misterio quizá no.


## Volcados de pila { #stack-dumps }

Para obtener una instantánea rápida de lo que hace un proceso *ahora mismo*, usa `dump`:

!!! info "Cuándo usar `run` o `dump`"

    Usa `run` cuando necesites puntos críticos estadísticos a lo largo del tiempo y archivos de salida.
    Usa `dump` cuando necesites un backtrace inmediato del estado actual de los hilos.

```bash
chronon dump --pid 12345
```

Esto imprime la pila de llamadas completa de cada hilo con indicadores de estado y
contexto del código fuente:

```
● Stack dump for PID 97626

  Interpreter #0

    ◎ Thread 97626 IDLE
      ├   0 smooth → first_profile.py:50
      ╰   1 <module> → first_profile.py:65
```

Los indicadores de estado te dicen qué hace cada hilo:

| Indicador | Significado |
|-------|---------|
| **GIL** | El hilo tiene el bloqueo global del intérprete (GIL) |
| **CPU** | El hilo se está ejecutando en un núcleo de CPU |
| **WAIT** | El hilo está esperando para adquirir el GIL |
| **ERR** | El hilo tiene una excepción activa |
| **IDLE** | Ninguno de los anteriores (en pausa, esperando E/S, etc.) |

`dump` es la forma más rápida de diagnosticar un proceso bloqueado o lento. Sin archivos
de salida, sin esperas, solo un backtrace instantáneo.

!!! tip "Usa `--locals` para ver las variables locales en los volcados"

    De forma predeterminada, Chronon solo muestra los nombres de las funciones y las líneas de código.
    Pasa `--locals` para incluir los nombres y valores de las variables locales en cada marco.


## Elegir un formato de salida { #choosing-an-output-format }

De forma predeterminada, Chronon escribe un flamegraph en SVG. Puedes elegir otro
formato con `--format`:

```bash
# Firefox Profiler (timeline, call tree, markers)
chronon run --pid 12345 --format gecko -o profile.gecko.json

# Speedscope (time-ordered and left-heavy views)
chronon run --pid 12345 --format speedscope -o profile.speedscope.json

# Compact binary (fastest capture, replay later)
chronon run --pid 12345 --format binary -o profile.bin

# Write a local flamegraph and stream the same samples to Pyroscope
chronon run --pid 12345 --format flamegraph --format pyroscope -o profile.svg
```

Consulta las [Guías prácticas](how-to.md#how-to-output-to-firefox-profiler) para ver
instrucciones paso a paso de cada formato, o
[Conceptos: Formatos de salida](concepts.md#output-formats) para saber cuándo elegir
cada uno.


## Próximos pasos { #next-steps }

- **[Guías prácticas](how-to.md)**; recetas orientadas a tareas para objetivos específicos,
  incluidos los canales de control en tiempo de ejecución para sesiones de larga duración.
- **[Conceptos](concepts.md)**; lectura de fondo sobre modos de perfilado,
  flamegraphs, pilas nativas, canales de control y más.
- **[Referencia de la CLI](cli-reference.md)**; referencia completa de comandos y opciones.
- **[API de Python](../python-api/index.md)**; perfilado y
  análisis programáticos desde código Python.
