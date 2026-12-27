---
description: "The Chronon binary profile format, version 5, specified byte by byte for people who read or write the files."
---

# Binary Profile Format

This page specifies the binary profile that `chronon run -f binary` and
[`profile_process()`](../python-api/reference.md#chronon.profile_process) write,
and that `chronon replay`, `chronon-query`, and
[`read_profile()`](../python-api/reference.md#chronon.read_profile) read. It is for
people who want to read or write these files with their own code, or change the
implementation in Chronon. It describes format version 5, byte by byte, and
explains why each part looks the way it does. To decide when to use the format, see
[Guide: Output Formats](../guide/concepts.md#output-formats).

## Overview

A sampling profiler collects far more data than it has distinct facts to report.
At 1,000 Hz, one thread produces 60,000 samples in a minute. Each sample holds a
call stack, often 20 to 50 frames deep, and each frame has a file name, a function
name, and a line number. Most of those stacks repeat, or differ only near the leaf
(the newest frame).

The format keeps every sample, with its timestamp and thread state, and removes
the repetition in three steps:

1. **Tables.** Each distinct string and each distinct frame is stored once.
   Everything else refers to it by index.
2. **Stack edits.** A sample stores only the difference between its stack and the
   previous stack of the same thread. A repeated stack costs one byte.
3. **Columns.** Thread IDs, timestamps, states, and stacks are stored in
   separate columns, which zstd can then compress one by one.

<figure class="chr-fig">
<svg viewBox="0 0 420 200" role="img" aria-labelledby="columns-title columns-desc">
  <title id="columns-title">Samples are taken row by row and stored column by column</title>
  <desc id="columns-desc">Three samples, each with a thread, a time, a state, and a stack. As taken, the equal values are apart. As stored, all threads lie together, then all times, all states, and all stacks.</desc>
  <text class="t-title t-start" x="6" y="16">TAKEN</text>
  <text x="70" y="40">sample 1</text>
  <text x="210" y="40">sample 2</text>
  <text x="350" y="40">sample 3</text>
  <rect class="fig-box" x="38" y="50" width="32" height="34"/>
  <rect class="fig-box" x="178" y="50" width="32" height="34"/>
  <rect class="fig-box" x="318" y="50" width="32" height="34"/>
  <rect class="fig-box" x="382" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="6" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="70" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="102" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="146" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="210" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="242" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="286" y="50" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="350" y="50" width="32" height="34"/>
  <text class="t-mono" x="22" y="71">T1</text>
  <text class="t-mono" x="54" y="71">0</text>
  <text class="t-mono" x="86" y="71">run</text>
  <text class="t-mono" x="118" y="71">A</text>
  <text class="t-mono" x="162" y="71">T1</text>
  <text class="t-mono" x="194" y="71">10</text>
  <text class="t-mono" x="226" y="71">run</text>
  <text class="t-mono" x="258" y="71">A</text>
  <text class="t-mono" x="302" y="71">T1</text>
  <text class="t-mono" x="334" y="71">20</text>
  <text class="t-mono" x="366" y="71">run</text>
  <text class="t-mono" x="398" y="71">B</text>
  <text class="t-title t-start" x="6" y="124">STORED</text>
  <text x="54" y="148">thread</text>
  <text x="158" y="148">time</text>
  <text x="262" y="148">state</text>
  <text x="366" y="148">stack</text>
  <rect class="fig-box" x="110" y="158" width="32" height="34"/>
  <rect class="fig-box" x="142" y="158" width="32" height="34"/>
  <rect class="fig-box" x="174" y="158" width="32" height="34"/>
  <rect class="fig-box" x="382" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="6" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="38" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="70" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="214" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="246" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="278" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="318" y="158" width="32" height="34"/>
  <rect class="fig-box fig-box--accent" x="350" y="158" width="32" height="34"/>
  <text class="t-mono" x="22" y="179">T1</text>
  <text class="t-mono" x="54" y="179">T1</text>
  <text class="t-mono" x="86" y="179">T1</text>
  <text class="t-mono" x="126" y="179">0</text>
  <text class="t-mono" x="158" y="179">10</text>
  <text class="t-mono" x="190" y="179">20</text>
  <text class="t-mono" x="230" y="179">run</text>
  <text class="t-mono" x="262" y="179">run</text>
  <text class="t-mono" x="294" y="179">run</text>
  <text class="t-mono" x="334" y="179">A</text>
  <text class="t-mono" x="366" y="179">A</text>
  <text class="t-mono" x="398" y="179">B</text>
</svg>
<figcaption>Gold marks values that repeat. Stored by column, they lie next to each other, and zstd makes them small.</figcaption>
</figure>

In a capture of 428,748 samples, a sample took 0.63 bytes on average, tables and
metadata included.
[Size and Throughput Measurements](#size-and-throughput-measurements) shows when
the format is smaller than the text formats and when it is larger. The cost of
collecting samples is a separate subject, covered in
[Profiling Fast](profiling-fast.md).

!!! note "Relationship to CPython's binary format"
    The format has the same goals as the one described in CPython's
    [profiling binary format documentation](https://github.com/python/cpython/blob/main/InternalDocs/profiling_binary_format.md).
    Both use deduplication, varints, and delta-encoded timestamps. The files are
    not interchangeable. Chronon stores samples in independent columnar blocks and
    has native frames and additional position fields.

---

## File Layout

A file has a fixed header, a run of sample blocks, two tables, optional metadata,
and a fixed footer, in this order.

Each section ends where the next one starts. Without metadata, `metadata_offset`
is 0 and the frame table ends at the footer.

The tables come after the samples because they grow for as long as the capture
runs. The writer keeps them in memory with one unfinished block, and appends
finished blocks to the file. At the end it writes the tables, the metadata, and
the footer, and then goes back to fill in the header. The output must therefore be
seekable, and only a finished file can be read.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 258" role="img" aria-labelledby="deferred-tables-title deferred-tables-desc">
  <title id="deferred-tables-title">The tables wait in memory until all blocks are in the file</title>
  <desc id="deferred-tables-desc">Blocks go into the file one after the other, while the string table and the frame table grow in memory. At the end the tables and the footer go behind the blocks, and the empty header is filled in and points to the tables.</desc>
  <text class="t-title" x="82" y="16">IN MEMORY</text>
  <text class="t-title" x="292" y="16">IN THE FILE</text>
  <rect class="fig-box fig-box--muted fig-out-4" x="222" y="28" width="140" height="34"/>
  <text class="t-off fig-out-4" x="292" y="49.5">empty</text>
  <g class="fig-in-4"><rect class="fig-box fig-box--accent" x="222" y="28" width="140" height="34"/><text x="292" y="49.5">header</text></g>
  <g class="fig-in-1"><rect class="fig-box" x="222" y="66" width="140" height="34"/><text x="292" y="87.5">block</text></g>
  <g class="fig-in-2"><rect class="fig-box" x="222" y="104" width="140" height="34"/><text x="292" y="125.5">block</text></g>
  <rect class="fig-box fig-box--muted" x="12" y="142" width="140" height="34"/>
  <rect class="fig-box fig-box--muted" x="12" y="180" width="140" height="34"/>
  <g class="fig-move-3" style="--x:210px">
    <rect class="fig-mask" x="12" y="142" width="140" height="34"/><rect class="fig-box fig-box--accent" x="12" y="142" width="140" height="34"/><text class="t-start" x="22" y="163.5">string table</text><rect class="fig-dot" x="108" y="155" width="8" height="8"/><rect class="fig-dot fig-in-1" x="120" y="155" width="8" height="8"/><rect class="fig-dot fig-in-2" x="132" y="155" width="8" height="8"/>
    <rect class="fig-mask" x="12" y="180" width="140" height="34"/><rect class="fig-box fig-box--accent" x="12" y="180" width="140" height="34"/><text class="t-start" x="22" y="201.5">frame table</text><rect class="fig-dot" x="108" y="193" width="8" height="8"/><rect class="fig-dot fig-in-1" x="120" y="193" width="8" height="8"/><rect class="fig-dot fig-in-2" x="132" y="193" width="8" height="8"/>
  </g>
  <g class="fig-in-4"><rect class="fig-box" x="222" y="218" width="140" height="34"/><text x="292" y="239.5">footer</text></g>
  <path class="fig-line fig-line--accent fig-in-4" d="M362 45 H392 V197 H363.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent fig-in-4" d="M392 159 H363.5" marker-end="url(#arrow-accent)"/>
</svg>
<figcaption>The tables grow until the last block is written, so they come after it. The header is filled in last.</figcaption>
</figure>

To read a file:

1. Read the header at offset 0 and the footer at `file_size - 32`.
2. Decode the string table, then the frame table. The footer has their entry
   counts.
3. Decode the blocks from offset 64 up to `string_table_offset`.

### Files from the CLI and from Python

The CLI and the Python API use the same layout and fill it differently:

| | `chronon run -f binary` | `profile_process()` |
|---|---|---|
| Order of the frames in a stack | Outermost caller first | Leaf first |
| Threads without frames | Left out | Stored as a sample with an empty stack |
| File name of a native frame | Source file if known, otherwise the module | Module |
| Column of a native frame | Stored if known | Never stored |
| Positions of a Python frame | Start line | Start line. With `opcodes=True` also the end line and both columns |

!!! warning "The file does not say which order it uses"
    No field records what wrote a file, so your reader has to be told. A stack
    of the main thread usually shows it: `<module>` is its outermost Python frame.
    `chronon replay -f binary` keeps the order of its input. Chronon's own tools do not
    convert the order either; see
    [Frames and their ordering](../python-api/concepts.md#frames-and-their-ordering).

### A complete small file

This script, `app.py`, does nothing but wait:

```python
import time

def wait():
    time.sleep(60)

wait()
```

The following commands run it and record it for 50 ms without compression, so
that the bytes are readable:

```bash
python3 - < app.py &
chronon run --pid $! -d 0.05 -f binary --binary-compression false -o tiny.bin
```

One such run wrote six samples of the stack `<module>`, `wait`, in that order. This
is the whole file, except for its metadata, which holds the user and host names.
Offsets are in decimal:

```text
Header
   0  48 43 41 54              magic, "HCAT"
   4  05 00 00 00              format version 5
   8  03 0e 06 00              Python 3.14.6
  12  e8 b3 15 88 7f 63 06 00  start timestamp 1798249255384040
  20  10 27 00 00 00 00 00 00  interval 10000 us (100 Hz)
  28  06 00 00 00              6 samples
  32  01 00 00 00              1 thread
  36  6e 00 00 00 00 00 00 00  string table at 110
  44  84 00 00 00 00 00 00 00  frame table at 132
  52  00 00 00 00              compression type 0, none
  56  94 00 00 00 00 00 00 00  metadata at 148

Block header
  64  13                       19 header bytes
  65  87 e9 d6 c0 f8 ef 98 03  base timestamp 1798249255384199
  73  90 4e                    interval 10000 us
  75  06 01                    6 samples, 1 stream
  77  20 1a 1c 04 1c 0c        six column descriptors

Block columns
  83  82 d2 8d 01 82 d2 8d 01  0: thread 2320642 of process 2320642
  91  00                       1: stream 0, repeated for all samples
  92  00 cf 01 01 01 02 01     2: residuals 0, -104, -1, -1, 1, -1 us
  99  00                       3: status 0 for every sample
 100  01 02 00 00 00 00 00     4: keep 0 frames and add 2, then 5 repeats
 107  01 00 01                 5: one byte per index, frames 0 and 1

String table
 110  07 3c 73 74 64 69 6e 3e     0: "<stdin>"
 118  08 3c 6d 6f 64 75 6c 65 3e  1: "<module>"
 127  04 77 61 69 74              2: "wait"

Frame table
 132  00 01 0c 0d 01 00 ff 00  0: "<stdin>", "<module>", line 6
 140  00 02 08 09 01 00 ff 00  1: "<stdin>", "wait", line 4

Footer
 312  03 00 00 00              3 strings
 316  02 00 00 00              2 frames
 320  58 01 00 00 00 00 00 00  file size 344
 328  00 (16 times)            checksum, unused
```

The five repeated stacks at offset 102 take one byte each. The following sections
explain every field and refer back to this file.

<figure class="chr-fig">
<svg viewBox="0 0 384 230" role="img" aria-labelledby="byte-to-name-title byte-to-name-desc">
  <title id="byte-to-name-title">From a sample to a function name</title>
  <desc id="byte-to-name-desc">The sample holds the numbers 0 and 1. Number 1 is a row of the frame table. That row holds the numbers 0 and 2, which are the strings stdin and wait, and the byte 08, which is line 4 in encoded form.</desc>
  <text class="t-start" x="4" y="26.5">sample</text>
  <rect class="fig-box" x="172" y="6" width="28" height="32"/><text class="t-mono" x="186" y="26.5">00</text>
  <rect class="fig-box fig-box--accent" x="200" y="6" width="28" height="32"/><text class="t-mono" x="214" y="26.5">01</text>
  <path class="fig-line fig-line--accent" d="M214 38 V92.5" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="4" y="110.5">frames</text>
  <text class="t-mono t-off" x="72" y="110.5">0</text>
  <rect class="fig-box" x="84" y="90" width="28" height="32"/><text class="t-mono" x="98" y="110.5">00</text>
  <rect class="fig-box" x="112" y="90" width="28" height="32"/><text class="t-mono" x="126" y="110.5">01</text>
  <rect class="fig-box" x="140" y="90" width="28" height="32"/><text class="t-mono" x="154" y="110.5">0c</text>
  <rect class="fig-box" x="168" y="90" width="22" height="32"/><text class="t-mono" x="179" y="110.5">…</text>
  <text class="t-mono t-accent" x="214" y="110.5">1</text>
  <rect class="fig-box fig-box--accent" x="226" y="90" width="28" height="32"/><text class="t-mono" x="240" y="110.5">00</text>
  <rect class="fig-box fig-box--accent" x="254" y="90" width="28" height="32"/><text class="t-mono" x="268" y="110.5">02</text>
  <rect class="fig-box fig-box--accent" x="282" y="90" width="28" height="32"/><text class="t-mono" x="296" y="110.5">08</text>
  <rect class="fig-box fig-box--accent" x="310" y="90" width="22" height="32"/><text class="t-mono" x="321" y="110.5">…</text>
  <text class="t-sm t-start" x="284" y="140">line 4, encoded</text>
  <path class="fig-line fig-line--accent" d="M240 122 V156 H72 V188.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M268 122 V188.5" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="4" y="206.5">strings</text>
  <text class="t-mono t-accent" x="72" y="206.5">0</text>
  <rect class="fig-box fig-box--accent" x="84" y="186" width="68" height="32"/>
  <text class="t-mono" x="118" y="206.5">&lt;stdin&gt;</text>
  <text class="t-mono t-off" x="172" y="206.5">1</text>
  <rect class="fig-box" x="184" y="186" width="68" height="32"/>
  <text class="t-mono" x="218" y="206.5">&lt;module&gt;</text>
  <text class="t-mono t-accent" x="268" y="206.5">2</text>
  <rect class="fig-box fig-box--accent" x="280" y="186" width="56" height="32"/>
  <text class="t-mono" x="308" y="206.5">wait</text>
</svg>
<figcaption>A sample holds the numbers of its frames, and a frame holds the numbers of its strings.</figcaption>
</figure>

---

## Variable-Length Integer Encoding

Most numbers in a profile are small, so most fields use as many bytes as the
value needs. On this page, `varint` means an unsigned integer in LEB128, and
`svarint` a signed integer that is zigzag-mapped first.

### Unsigned varint (LEB128)

LEB128 (Little Endian Base 128) is also used by Protocol Buffers, DWARF, and
WebAssembly. Each byte holds seven bits of the value, lowest bits first. The high
bit is a **continuation flag**: 1 means that more bytes follow, 0 marks the last
byte.

```
encode(value):                          decode():
    while value >= 0x80:                    result = 0
        emit (value & 0x7F) | 0x80          shift  = 0
        value >>= 7                         loop:
    emit value                                  byte = next_byte()
                                                result |= (byte & 0x7F) << shift
                                                if byte < 0x80: return result
                                                shift += 7
```

| Value range          | Bytes | Example |
|----------------------|-------|---------|
| 0 to 127             | 1     | 127 is `7F` |
| 128 to 16,383        | 2     | 300 is `AC 02` |
| 16,384 to 2,097,151  | 3     | 16,384 is `80 80 01` |
| 2,097,152 and above  | 4 to 10 | A 64-bit value needs at most 10 bytes |

For 300, the low seven bits are `2C`. With the continuation flag they become `AC`.
The remaining bits, 300 >> 7 = 2, give the last byte `02`.

<figure class="chr-fig">
<svg viewBox="0 0 400 186" role="img" aria-labelledby="leb128-title leb128-desc">
  <title id="leb128-title">The number 300 as two LEB128 bytes</title>
  <desc id="leb128-desc">In binary, 300 is 10 0101100. The low seven bits go into the first byte behind a flag of 1, which gives AC. The other two bits go into the second byte behind a flag of 0, which gives 02.</desc>
  <text class="t-start" x="44" y="28.5">300</text>
  <rect class="fig-box" x="112" y="10" width="20" height="28"/>
  <text class="t-mono" x="122" y="28.5">1</text>
  <rect class="fig-box" x="132" y="10" width="20" height="28"/>
  <text class="t-mono" x="142" y="28.5">0</text>
  <rect class="fig-box fig-box--accent" x="176" y="10" width="20" height="28"/>
  <text class="t-mono" x="186" y="28.5">0</text>
  <rect class="fig-box fig-box--accent" x="196" y="10" width="20" height="28"/>
  <text class="t-mono" x="206" y="28.5">1</text>
  <rect class="fig-box fig-box--accent" x="216" y="10" width="20" height="28"/>
  <text class="t-mono" x="226" y="28.5">0</text>
  <rect class="fig-box fig-box--accent" x="236" y="10" width="20" height="28"/>
  <text class="t-mono" x="246" y="28.5">1</text>
  <rect class="fig-box fig-box--accent" x="256" y="10" width="20" height="28"/>
  <text class="t-mono" x="266" y="28.5">1</text>
  <rect class="fig-box fig-box--accent" x="276" y="10" width="20" height="28"/>
  <text class="t-mono" x="286" y="28.5">0</text>
  <rect class="fig-box fig-box--accent" x="296" y="10" width="20" height="28"/>
  <text class="t-mono" x="306" y="28.5">0</text>
  <path class="fig-line fig-line--accent" d="M246 38 L133 96.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line" d="M132 38 L317 96.5" marker-end="url(#arrow)"/>
  <rect class="fig-panel" x="44" y="98" width="20" height="28"/>
  <text class="t-mono" x="54" y="116.5">1</text>
  <rect class="fig-box fig-box--accent" x="64" y="98" width="20" height="28"/>
  <text class="t-mono" x="74" y="116.5">0</text>
  <rect class="fig-box fig-box--accent" x="84" y="98" width="20" height="28"/>
  <text class="t-mono" x="94" y="116.5">1</text>
  <rect class="fig-box fig-box--accent" x="104" y="98" width="20" height="28"/>
  <text class="t-mono" x="114" y="116.5">0</text>
  <rect class="fig-box fig-box--accent" x="124" y="98" width="20" height="28"/>
  <text class="t-mono" x="134" y="116.5">1</text>
  <rect class="fig-box fig-box--accent" x="144" y="98" width="20" height="28"/>
  <text class="t-mono" x="154" y="116.5">1</text>
  <rect class="fig-box fig-box--accent" x="164" y="98" width="20" height="28"/>
  <text class="t-mono" x="174" y="116.5">0</text>
  <rect class="fig-box fig-box--accent" x="184" y="98" width="20" height="28"/>
  <text class="t-mono" x="194" y="116.5">0</text>
  <rect class="fig-panel" x="236" y="98" width="20" height="28"/>
  <text class="t-mono" x="246" y="116.5">0</text>
  <rect class="fig-box" x="256" y="98" width="20" height="28"/>
  <text class="t-mono t-off" x="266" y="116.5">0</text>
  <rect class="fig-box" x="276" y="98" width="20" height="28"/>
  <text class="t-mono t-off" x="286" y="116.5">0</text>
  <rect class="fig-box" x="296" y="98" width="20" height="28"/>
  <text class="t-mono t-off" x="306" y="116.5">0</text>
  <rect class="fig-box" x="316" y="98" width="20" height="28"/>
  <text class="t-mono t-off" x="326" y="116.5">0</text>
  <rect class="fig-box" x="336" y="98" width="20" height="28"/>
  <text class="t-mono t-off" x="346" y="116.5">0</text>
  <rect class="fig-box" x="356" y="98" width="20" height="28"/>
  <text class="t-mono" x="366" y="116.5">1</text>
  <rect class="fig-box" x="376" y="98" width="20" height="28"/>
  <text class="t-mono" x="386" y="116.5">0</text>
  <text class="t-mono" x="124" y="146">AC</text>
  <text class="t-mono" x="316" y="146">02</text>
  <path class="fig-line fig-line--faint" d="M54 130 V162 M246 130 V162"/>
  <text class="t-sm t-start" x="44" y="178">1: more bytes follow</text>
  <text class="t-sm t-start" x="236" y="178">0: last byte</text>
</svg>
<figcaption>Seven bits go into each byte, the lowest seven first. The bit in front says whether another byte follows.</figcaption>
</figure>

### Signed varint (zigzag + LEB128)

In two's complement, -1 has all bits set, so a 32-bit -1 would take five LEB128
bytes. The format uses -1 often, to mean "no line number" or "no column".
**Zigzag encoding** maps numbers that are close to zero, of either sign, to small
unsigned numbers:

| Signed   | 0 | -1 | 1 | -2 | 2 | 63  | -64 | 64  |
|----------|---|----|---|----|---|-----|-----|-----|
| Unsigned | 0 | 1  | 2 | 3  | 4 | 126 | 127 | 128 |

```
# N is the bit width, 32 or 64
encode:  zigzag = (value << 1) ^ (value >> (N-1))
decode:  value  = (zigzag >> 1) ^ -(zigzag & 1)
```

The shift `value >> (N-1)` is arithmetic: it gives all ones for a negative
value and zero otherwise. The result is then written as an unsigned varint, so
every value from -64 to 63 takes one byte.

### Where varints are used

Block headers, string lengths, table indices, thread IDs, timestamps, and stack
edits are varints. Each field has a width, `u32` or `u64`, and the reader rejects
a varint that does not fit. Three kinds of data have fixed sizes: the integers in
the file header and footer, the eight-byte length in front of each compressed
table, and the thread IDs in the metadata. Frame indices in samples use
[byte planes](#frame-byte-planes).

---

## Header

The header is 64 bytes long. Its integers are little-endian.

| Offset | Size | Type | Field | Meaning and legal values |
|---:|---:|---|---|---|
| 0  | 4 | u32   | Magic | `0x54414348`, stored as the bytes `48 43 41 54` (`HCAT`). For `TACH`, see [Byte Order and Portability](#byte-order-and-portability). |
| 4  | 4 | u32   | Format version | 5. The reader rejects every other value. |
| 8  | 4 | bytes | Python version | Major, minor, and micro version of the profiled interpreter, then a reserved byte, written as 0. The version is 0.0.0 if Chronon did not determine it, as with `--native-only`. |
| 12 | 8 | u64   | Start timestamp | Microseconds since the Unix epoch. |
| 20 | 8 | u64   | Sample interval | The requested interval in microseconds. 0 means no fixed interval, as with `--rate max`. |
| 28 | 4 | u32   | Sample count | Samples in all blocks together. |
| 32 | 4 | u32   | Thread count | Distinct (process ID, thread ID) pairs in the file. |
| 36 | 8 | u64   | String table offset | At least 64. |
| 44 | 8 | u64   | Frame table offset | At or after the string table offset, and not past the footer. |
| 52 | 4 | u32   | Compression type | 0 = none, 1 = zstd. |
| 56 | 8 | u64   | Metadata offset | 0 = no metadata. Otherwise at or after the frame table offset, and before the footer. |

The sample interval is what the user asked for. The interval that the capture
achieved is in the [metadata](#capture-metadata).

!!! info "Placeholder header"
    The writer puts 64 zero bytes at the start of the file and replaces them at
    the end of the capture. An unfinished file therefore fails the magic check.

---

## Sample Data, Version 5

Samples are grouped into **blocks**. A block is a short header followed by six
columns. Values of one kind resemble each other, so they compress better in a
column than mixed with the other fields of each sample.

Every block can be decoded without the blocks before it. This bounds the memory
of the writer and the reader, and lets a reader skip a block after reading only
its header. The cost is that compression cannot use repetition across blocks.

Sample data starts at offset 64 and ends at `string_table_offset`. Blocks follow
each other without padding, and an empty profile has none.

Within a block, a **stream** is the sequence of samples from one thread of one
process. Timestamps and stacks are encoded relative to the previous sample in the
same stream, so threads that take turns do not disturb each other.

The block header holds these fields:

| Field | Type | Meaning and legal values |
|---|---|---|
| Header length | u8 | Bytes in the block header, this byte included. At most 91. |
| Base timestamp | varint u64 | Predicted timestamp of the first sample of every stream, in Unix microseconds. |
| Interval | varint u64 | Expected distance between two samples of a stream, in microseconds. |
| Sample count | varint u32 | 1 to 65,536. |
| Stream count | varint u32 | 1 to the sample count. |
| Six column descriptors | varints | Codec and size of each column, in column order. |

A column descriptor is the `u32` varint `(raw_length << 2) | codec`, where
`raw_length` is the size of the column after decompression. For codec 1, a second
varint gives the stored size:

| Codec | Meaning | Stored size |
|---|---|---|
| 0 | Raw bytes | `raw_length` |
| 1 | One zstd frame | From the second varint. More than 0 and less than `raw_length`. |
| 2 | One repeated byte | 1. `raw_length` must be more than 1. |
| 3 | Reserved | Invalid |

In the [small file](#a-complete-small-file), the descriptor `20` is 32: 8 raw
bytes. `1a` is 26: one byte, repeated 6 times.

The columns follow the header in the same order. Codec 1 is legal only if the file
header has compression type 1. The writer uses codec 2 for a column whose bytes are
all equal, and codec 1 for other columns when zstd makes them smaller. The
reader rejects header bytes that no field uses.

### Column order

| Column | Content |
|---|---|
| 0 | Stream dictionary: for each stream, thread ID (varint `u64`) and process ID (varint `u32`) |
| 1 | For each sample, the index of its stream, as a varint `u32` |
| 2 | For each sample, a [timestamp residual](#exact-timestamps), as an svarint `i64` |
| 3 | [Status flags](#status-flags), constant or as bit planes |
| 4 | [Stack edits](#stack-edits), in sample order |
| 5 | The new frame indices of those edits, in [byte planes](#frame-byte-planes) |

Stream indices start at 0. A thread ID is nonzero, a process ID is between 1 and
`i32::MAX`, and each pair occurs once per block. Column 1 lists the samples in the
order in which they were recorded, across all threads and processes.

### Exact timestamps

Samples arrive at nearly regular intervals. The writer predicts each timestamp
from the previous one in the same stream and stores the error, called the
residual:

```text
previous = base_timestamp - interval      at the start of each stream

residual = timestamp - previous - interval
previous = timestamp
```

The reader computes `timestamp = previous + interval + residual`. In the small
file, the second sample came 104 microseconds early, so its residual is -104.

No precision is lost. The arithmetic is modulo 2^64 with the residual taken as a
signed 64-bit integer, so every `u64` timestamp can be stored, even if the clock
steps back. With interval 0, the prediction is the previous timestamp. The
interval is stored in each block, so a change of interval does not affect earlier
samples.

### Status flags

Each sample has a status byte that records what the thread was doing:

| Bit | Mask   | Name            | Meaning                                     |
|-----|--------|-----------------|---------------------------------------------|
| 0   | `0x01` | `HAS_GIL`       | Thread holds the GIL                        |
| 1   | `0x02` | `ON_CPU`        | Thread is running on a CPU core or ready to |
| 2   | `0x04` | `UNKNOWN`       | Thread state could not be determined        |
| 3   | `0x08` | `GIL_REQUESTED` | Thread is waiting to acquire the GIL (Python 3.15 and patched 3.12) |
| 4   | `0x10` | `HAS_EXCEPTION` | Thread is raising or handling an exception (Python 3.15) |
| 5   | `0x20` | `IN_GC`         | Interpreter is in garbage collection        |
| 6-7 |        |                 | Reserved. The reader ignores them.          |

Flags combine: `0x03` is a thread that holds the GIL and is on a CPU. Recordings
made with `--perf` do not read the Python thread state, so their samples have
`0x06` (`ON_CPU | UNKNOWN`). Which flags a capture can set depends on its mode and
on the Python version; see
[Sampling Python](sampling-python.md#gil-cpu-and-other-status-flags).

If column 3 is one byte long after decompression, that byte is the status of every
sample. A longer column contains:

1. A mask of the bits that vary within the block. It is not zero.
2. The value of the bits that are set in every sample. It shares no bit with the
   mask.
3. One bit plane for each bit in the mask, lowest bit first. A plane has
   `ceil(sample_count / 8)` bytes. Bit 0 of its first byte belongs to the first
   sample, and unused bits at the end are zero.

### Stack edits

A stack is a list of frame indices. It starts with the outermost caller in files from
the CLI, and with the leaf in files from
[`profile_process()`](#files-from-the-cli-and-from-python). Column 4 has one command for
each sample, which turns the previous stack of the stream into the new one:

| Command (varint `u32`) | Followed by (varint `u32` each) | Effect |
|---|---|---|
| 0 | | Repeat the previous stack. |
| 1 to `u32::MAX - 1` | `count` | Keep the first `command - 1` frames of the previous stack, then append `count` indices from column 5. |
| `u32::MAX` | `offset`, `count` | Replace the stack with `count` indices that column 5 delivered earlier in this block, starting at index `offset`. |

Calls and returns happen at the leaf, so with the outermost caller first, an edit
usually stores few frames. In a leaf-first file, a new leaf changes the first
index, so the edit stores the whole stack again or copies an earlier one.

The next figure shows a first stack, an edit, and a repeat. Column 4 stores them as
`01 03`, `03 01`, and `00`:

<figure class="chr-fig">
<svg viewBox="0 0 360 180" role="img" aria-labelledby="stack-edits-title stack-edits-desc">
  <title id="stack-edits-title">Three samples of one thread as stack edits</title>
  <desc id="stack-edits-desc">The first sample has the stack main, serve, parse, and stores all three frames. The second has main, serve, send, and stores only send. The third has the same stack as the second and stores no frame.</desc>
  <text x="62" y="16.5">sample 1</text>
  <rect class="fig-box fig-box--accent" x="12" y="30" width="100" height="34" rx="5"/>
  <text class="t-mono" x="62" y="51.5">parse</text>
  <rect class="fig-box fig-box--accent" x="12" y="70" width="100" height="34" rx="5"/>
  <text class="t-mono" x="62" y="91.5">serve</text>
  <rect class="fig-box fig-box--accent" x="12" y="110" width="100" height="34" rx="5"/>
  <text class="t-mono" x="62" y="131.5">main</text>
  <text x="62" y="170">3 new</text>
  <text x="180" y="16.5">sample 2</text>
  <rect class="fig-box fig-box--accent" x="130" y="30" width="100" height="34" rx="5"/>
  <text class="t-mono" x="180" y="51.5">send</text>
  <rect class="fig-box" x="130" y="70" width="100" height="34" rx="5"/>
  <text class="t-mono" x="180" y="91.5">serve</text>
  <rect class="fig-box" x="130" y="110" width="100" height="34" rx="5"/>
  <text class="t-mono" x="180" y="131.5">main</text>
  <text x="180" y="170">1 new</text>
  <text x="298" y="16.5">sample 3</text>
  <rect class="fig-box" x="248" y="30" width="100" height="34" rx="5"/>
  <text class="t-mono" x="298" y="51.5">send</text>
  <rect class="fig-box" x="248" y="70" width="100" height="34" rx="5"/>
  <text class="t-mono" x="298" y="91.5">serve</text>
  <rect class="fig-box" x="248" y="110" width="100" height="34" rx="5"/>
  <text class="t-mono" x="298" y="131.5">main</text>
  <text x="298" y="170">repeat</text>
</svg>
<figcaption>A sample stores only the frames in gold, the ones that the sample before it did not have.</figcaption>
</figure>

Each stream starts a block with an empty stack, and its first command cannot be 0.
An empty first stack is written as command 1 with count 0.

A copy command consumes nothing from column 5. Its range is not empty and lies
within the indices that earlier commands consumed. It serves a thread that
alternates between unrelated deep stacks. The writer looks for a copy only when a
stack has at least eight frames and starts with a different frame than the previous one,
and remembers at most 256 stacks per block.

### Frame byte planes

Column 5 is empty if no command adds a frame. Otherwise its first byte is the
width of an index, from 1 to 4 bytes. Then come that many planes of equal size:
the lowest byte of every index, then the second byte of every index, and so on. The
writer uses the smallest width that holds the largest index in the block.

For example, the indices `[0x0123, 0x0456]` are stored as `02`, `23 56`, `01 04`.

Neighboring indices often share their high bytes, so a plane of high bytes
compresses well. The reader also avoids decoding a varint for each index.

### Block limits and access

The reader checks these limits before it allocates memory:

| Limit | Value |
|---|---|
| Samples in a block | 65,536 |
| Size of all six columns, decompressed | 8 MiB |
| Sum of the deepest stack of each stream | 2,097,152 indices (8 MiB) |

The last limit stops copy commands from multiplying memory use across streams. A
stream counts with its deepest stack in the block, even after the stack becomes
shorter, because its buffer can stay allocated. The writer starts a new block
before it reaches the limit, and the decoder checks it before each stack change.

The writer aims for blocks of 1 MiB, estimated before the status bits are packed.
It also ends a block at the sample limit, before a change of interval, and for a
snapshot, which is a copy of the profile made while the capture runs.

Chronon's own reader goes through the blocks in order. It groups up to 4,096
consecutive repeats of one stream into a batch and keeps every timestamp and
status. It has no index for seeking and no parallel decoder, although the format
allows both. For copy commands it caches at most 256 ranges and 1 MiB of indices,
and decodes further ranges again.

The implementation is in the
[`columnar`](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-formats/src/collectors/binary_format/columnar/mod.rs)
module:
[`header.rs`](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-formats/src/collectors/binary_format/columnar/header.rs)
validates block headers,
[`columns.rs`](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-formats/src/collectors/binary_format/columnar/columns.rs)
handles codecs and planes, and
[`encoder.rs`](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-formats/src/collectors/binary_format/columnar/encoder.rs)
and
[`decoder.rs`](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-formats/src/collectors/binary_format/columnar/decoder.rs)
keep the state of each stream.

---

## Table Compression, Version 5

With compression type 0, the string and frame tables are stored as the next two
sections describe them. With compression type 1, each table is stored as:

| Offset | Size | Type | Meaning |
|---:|---:|---|---|
| 0 | 8 | u64 | Decoded length of the table |
| 8 | rest of the section | bytes | The table |

If the stored bytes are as many as the decoded length, they are the table itself.
If they are fewer, they are one zstd frame. More is invalid. The writer stores a
table uncompressed when zstd does not make it smaller. An empty table is a decoded
length of 0 and nothing else.

The reader accepts a zstd window of at most 8 MiB. It allocates memory as entries
arrive, so a false length or count cannot make it reserve memory in advance. A
table must end exactly at its decoded length.

## String Table

The string table holds every file name and function name once, in UTF-8. An
entry's index is its position, starting at 0. The footer has the number of entries.

| Field | Type | Meaning |
|---|---|---|
| Length | varint u32 | Number of bytes that follow |
| Data | bytes | UTF-8 text, without a terminator |

`wait` is stored as `04 77 61 69 74`. Because the length comes first, a string can
contain null bytes.

File names and function names share the table. For each new frame, the writer adds
the file name and then the function name, unless the string is already present.

---

## Frame Table

A frame is one location in the code. The frame table holds every distinct
combination of the following fields once. The footer has the number of entries, and
an entry's position is the index that samples use.

| Field | Type | Meaning and legal values |
|---|---|---|
| File name | varint u32 | Index into the string table |
| Function name | varint u32 | Index into the string table |
| Line | svarint i32 | Start line, or -1 if unknown |
| End line delta | svarint i32 | End line minus start line |
| Column | svarint i32 | Start column, or -1 if unknown |
| End column delta | svarint i32 | End column minus start column |
| Opcode | u8 | Python opcode that was executing, 0 to 254. 255 means not captured. |
| Kind | u8 | 0 = Python, 1 = native (C, C++, Rust), 2 = kernel. Other values are invalid. |

An end position of -1 means unknown. If the start is known and the end is not, the
delta is `-1 - start`, so that the sum is -1. If the start is unknown, the delta is
0 and the end is -1 whatever the delta says.

Which positions a recording contains depends on
[what wrote it](#files-from-the-cli-and-from-python). The CLI and the API store the
opcode of Python frames only on request, with `--opcodes` or `opcodes=True`.
Synthetic frames, such as `<GC>` and `<import json>`, are Python frames with the
file name `~` and no position at all.

The first frame of the small file shows the usual case:

```text
00   file name     string 0, "<stdin>"
01   function      string 1, "<module>"
0c   line          6
0d   end line      delta -7, so 6 - 7 = -1, unknown
01   column        -1, unknown
00   end column    delta 0, unknown because the column is
ff   opcode        not captured
00   kind          Python
```

An entry takes at least 8 bytes. In six recordings checked for this page, the
average was between 8.6 and 9.3.

The table has no field for a native program counter, a symbol offset, or a separate
module name. `chronon replay` uses the file name as the module and zero for the
addresses. Function names are stored as text, so names of generated code remain
readable after the target exits.

---

## Capture Metadata

This optional section records where a profile came from: the Chronon version and,
for each process, its host, user, command line, labels, and thread names. It is
never compressed, and it does not refer to the string table, so a tool can read it
without decoding anything else.

```
u8      section_version (= 2)
optstr  profiler_version
varint  process_count ; process_count × {
    varint pid
    optstr host ; optstr user ; optstr command_line ; optstr name
    varint label_count ; label_count × { lpstr key ; lpstr value }
    varint thread_count ; thread_count × { u64 tid ; lpstr name }
}

lpstr  := varint byte_len ; byte_len × UTF-8 bytes
optstr := u8 present (0|1) ; if 1 { lpstr }
```

- Every `varint` here is a `u32`.
- The section version is independent of the format version. The reader accepts only 2.
- An `optstr` distinguishes an absent value from an empty string. Its first byte is
  0 or 1.
- Thread IDs are nonzero and always little-endian. If a thread ID or a label key
  occurs twice, the last one counts.
- The reader ignores bytes after the last process.
- A nonzero `metadata_offset` that points at the footer is an error, because the
  section has at least a version byte.

The writer adds the label `chronon.sample_interval_ns` to the first process. Its
value is the measured mean interval between sampling passes in nanoseconds, as decimal
text. Recordings made with `--perf` do not have it.

Merging captures concatenates their process lists, so each process keeps its own
labels, and a label that describes the whole run is on every process.
`chronon replay` keeps the section when it writes binary output, with or without
`--merge`. Other formats show the fields for which they have a place.

---

## Footer

The footer is the last 32 bytes of the file.

| Offset | Size | Type | Field | Meaning and legal values |
|---:|---:|---|---|---|
| 0  | 4  | u32   | String count | Entries in the string table |
| 4  | 4  | u32   | Frame count | Entries in the frame table |
| 8  | 8  | u64   | File size | Size of the whole file in bytes |
| 16 | 16 | bytes | Checksum | Reserved, written as zeros |

The reader rejects a file whose real size differs from the stored one, which
detects a truncated copy.

---

## Compression and I/O

Compression is on by default for `chronon run -f binary` and for
`chronon replay -f binary`, with or without `--merge`.
`--binary-compression false` turns zstd off. Constant columns still use codec 2.
The header, the block headers, the metadata, and the footer are never compressed.

The writer compresses each column on its own with zstd level 3. There is one
exception, for frame indices that hardly compress. If column 5 has at least
64 KiB, the writer first compresses two samples of 1 KiB from each byte plane with
levels 1 and 3. It uses level 1 for the column if the samples keep at least 75% of
their size and level 3 saves less than 1%. This choice does not change the format.

During a capture the writer holds one block in memory and appends each finished
block to its output, without an uncompressed temporary file. A snapshot copies the
finished blocks as they are.

The CLI writes to a temporary file next to the destination and renames it when the
file is complete. If the capture fails, it removes the temporary file, so an
incomplete capture never replaces the destination. `profile_process()` writes to the
destination directly and empties an existing file when the capture starts.

The reader decodes the tables first and then one block at a time. It checks column
lengths, stream and frame indices, stack edits, copy ranges, and the total sample
count, and it rejects truncated blocks and unused column bytes.

---

## Byte Order and Portability

Chronon writes little-endian integers on every machine. The magic number tells a
reader the byte order:

| First four bytes | Fixed-width integers |
|---|---|
| `48 43 41 54` (`HCAT`) | Little-endian. Chronon always writes this. |
| `54 41 43 48` (`TACH`) | Big-endian in the header, the footer, and the decoded length of compressed tables. |

Everything else is the same in both cases. Varints and byte planes are sequences of
single bytes in a defined order, and thread IDs in the metadata are always
little-endian.

---

## Size and Throughput Measurements

### Compared with the text formats

A binary file has a fixed cost for its header, tables, and metadata, and then adds
very little for each sample. Text formats start smaller and grow faster. The
following table gives the size in bytes of three captures, each converted from
binary with `chronon replay`:

| Format | 305 samples, 1 thread | 2,548 samples, 5 threads | 428,748 samples, 5 threads |
|---|---:|---:|---:|
| `binary` | 1,300 | 8,192 | 269,590 |
| `binary`, without zstd | 1,915 | 22,148 | 1,911,186 |
| `stackcollapse` | 819 | 329,145 | 14,059,748 |
| `speedscope` | 2,093 | 72,444 | 3,435,367 |
| `gecko` | 6,110 | 228,748 | 5,265,598 |

The first capture is `time.sleep(3)` at 100 Hz. The other two are a program in
which four threads parse, unparse, and tokenize standard library modules, for 5
seconds at 100 Hz and for 20 seconds at 5 kHz. All three used Python 3.14.6 on
Linux x86-64, without native frames.

- **Few distinct stacks**: `stackcollapse` is the smallest. It merges equal stacks
  into one line with a count, and loses the time and state of each sample.
- **Many samples and many distinct stacks**: `binary` was 13 times smaller than
  `speedscope`, 20 times smaller than `gecko`, and 52 times smaller than
  `stackcollapse`, which writes every distinct stack in full.

A compressed text file comes much closer. With `gzip`, the largest `gecko` file
shrinks to 501,089 bytes, about twice the binary file, and the `speedscope` file to
190,608 bytes, which is smaller than the binary file. Speedscope stores durations
in place of the recorded timestamps.

### Compared with version 4

The repository includes two benchmark programs:

```bash
cargo run --release -p chronon-formats --example binary_bench -- \
    /tmp/chronon-bench
cargo run --release -p chronon-formats --example binary_repack -- \
    /tmp/chronon-repack input.bin
```

`binary_bench` generates eight deterministic workloads of 262,144 samples each. It
reports the file size, the write, finalization, and read times, and a checksum over
the decoded samples. In `random-stacks` the frame IDs are correlated, and in
`independent-random` they are not. `alternating-stacks` switches between unrelated
256-frame stacks, and `shared-stacks` gives 160 streams the same changing stack.

The table compares version 5 with version 4 at commit `fa2f620c`, both with zstd.
Write times include sample generation and finalization, and read times include a
checksum over every decoded frame:

| Workload | v4 bytes | v5 bytes | Reduction | Write speedup | Read speedup |
|---|---:|---:|---:|---:|---:|
| `single-stable` | 126,420 | 35,978 | 71.5% | 1.02× | 1.06× |
| `five-cpu` | 534,202 | 240,765 | 54.9% | 1.68× | 3.02× |
| `merge-160` | 617,569 | 241,120 | 61.0% | 1.71× | 3.01× |
| `deep-tail` | 1,361,454 | 240,748 | 82.3% | 3.70× | 12.97× |
| `random-stacks` | 12,884,533 | 7,750,279 | 39.8% | 1.76× | 2.39× |
| `independent-random` | 16,262,017 | 13,038,255 | 19.8% | 4.32× | 3.54× |
| `alternating-stacks` | 915,251 | 237,924 | 74.0% | 3.16× | 12.46× |
| `shared-stacks` | 944,944 | 242,748 | 74.3% | 2.58× | 3.38× |

The sizes are deterministic. To reproduce the version 4 column, copy
`binary_bench.rs` into a checkout of that commit and run it there. The speedups are
medians of seven runs on an AMD Ryzen AI Max+ 395 with Linux x86-64 and Rust
1.98.0. Each process was pinned to CPU 3, and the order of the two versions
alternated. The host was shared, so other work affected the times.

Without zstd, the version 5 files were 15% to 98% smaller. Median peak memory (RSS)
of the whole benchmark process was 10.2 MiB for version 4 and 12.5 MiB for version 5.

These numbers describe the tested workloads only. Every workload has a table of
4,096 frames, even `single-stable`, which uses few of them. Most of its reduction
comes from compressing that table, so a capture with few frames gains less. Because
blocks are compressed independently, a capture can also be larger than one long
compressed stream would be.

Eleven real captures were converted from version 4 to version 5. The set includes
Python, native, free-threaded, merged, and thread-name captures, and every sample
and all metadata survived. The sizes are complete files with zstd:

| Samples | v4 bytes | v5 bytes | Reduction |
|---:|---:|---:|---:|
| 246,432 | 163,972 | 114,460 | 30.2% |
| 78,641 | 74,914 | 54,275 | 27.6% |
| 8,213 | 23,830 | 17,587 | 26.2% |
| 3,436 | 2,875 | 2,139 | 25.6% |
| 1,825 | 7,868 | 3,803 | 51.7% |
| 1,207 | 4,505 | 2,521 | 44.0% |
| 1,204 | 4,707 | 2,674 | 43.2% |
| 442 | 2,661 | 1,824 | 31.5% |
| 220 | 1,400 | 1,084 | 22.6% |
| 190 | 1,594 | 1,231 | 22.8% |
| 51 | 494 | 491 | 0.6% |

The captures are not in the repository, and which row belongs to which kind of
capture was not recorded.

`binary_repack` runs a similar check on your own version 5 files: it encodes a
capture again with and without zstd and compares every sample. It rejects captures
with kernel frames.

### How the representation was chosen

These experiments led to the current design. The programs and inputs behind them
are not in the repository, so the numbers cannot be reproduced from it.

- **Block size.** Targets of 256 KiB, 512 KiB, 1 MiB, 2 MiB, and 4 MiB were tested.
  For irregular stacks, 2 MiB and 4 MiB made the file 3.4% and 5.1% smaller than
  1 MiB, but raised peak RSS from about 12.6 MiB to 18.2 MiB and 29.4 MiB. The
  target stayed at 1 MiB.
- **Compression.** Compressing each column separately beat one zstd frame for all
  columns on interleaved and irregular stacks. Higher zstd levels saved little on
  structured inputs and took much longer.
- **Frame indices.** Byte planes reduced the index column of the irregular input from
  11.9 MB to 7.5 MB, more than bit packing or bit planes. They also helped with
  independently random indices.
- **Stacks.** Dictionaries of whole stacks and prefix tries made the stack columns
  larger for deep, irregular, and random stacks. A small cache of whole stacks kept
  the gain for alternating stacks, and it stops searching after 256 candidates to
  limit the work on stacks that keep changing.
- **Timestamps.** Predicting from an adaptive average or an absolute phase helped
  some synthetic inputs. On the largest real capture, it increased the column from
  91,086 bytes to between 114,437 and 298,462 bytes.
- **Block headers.** A fixed header of 72 bytes made the smallest real capture 540
  bytes. The compact header makes it 491.

## See also

- [Guide: Output Formats](../guide/concepts.md#output-formats)
- [Guide: Binary format compatibility](../guide/how-to.md#binary-format-compatibility)
- [Guide: CLI Reference](../guide/cli-reference.md)
- [Profiling Fast](profiling-fast.md)
- [Sampling Python](sampling-python.md)
