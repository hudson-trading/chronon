"""Publish two distinct thread contexts and inspect the labels on received samples."""
import ctypes
import gzip
import io
import mmap
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def publish():
    library = ctypes.CDLL("./otel_tls.so")
    schema = b"\x12\x26\x0a\x1athreadlocal.schema_version\x12\x08\x0a\x06tls_v1"
    payload = ctypes.create_string_buffer(schema)
    fd = os.memfd_create("OTEL_CTX")
    os.ftruncate(fd, 32)
    with mmap.mmap(fd, 32) as mapping:
        os.close(fd)
        mapping[:] = struct.pack("8sIIQQ", b"OTEL_CTX", 2, len(schema), 1, ctypes.addressof(payload))
        def worker(value):
            record = ctypes.create_string_buffer(bytes([value])*16 + bytes([value+10])*8 + b"\x01")
            library.set_context(record)
            time.sleep(3)
        workers = [threading.Thread(target=worker, args=(n,)) for n in [1, 2]]
        for thread in workers:
            thread.start()
        for thread in workers:
            thread.join()


def varint(stream):
    value = 0
    for shift in range(0, 70, 7):
        byte = stream.read(1)[0]
        value |= (byte & 127) << shift
        if byte < 128:
            return value
    raise ValueError("malformed varint")


def fields(data):
    stream = io.BytesIO(data)
    message = {}
    while stream.tell() < len(data):
        key = varint(stream)
        tag, wire = divmod(key, 8)
        assert wire in (0, 2)
        value = stream.read(varint(stream)) if wire == 2 else varint(stream)
        message.setdefault(tag, []).append(value)
    return message


def decoded_labels(body):
    for series in fields(gzip.decompress(body))[1]:
        for raw in fields(series)[2]:
            profile = fields(fields(raw)[1][0])
            table = profile[6]
            for sample in profile[2]:
                labels = {}
                for encoded in fields(sample).get(3, []):
                    pair = fields(encoded)
                    if 2 in pair:
                        labels[table[pair[1][0]]] = table[pair[2][0]]
                yield labels.get(b"trace_id"), labels.get(b"span_id")


class Receiver(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()

    def do_POST(self):
        bodies.append(self.rfile.read(int(self.headers["Content-Length"])))
        self.do_GET()


if sys.argv[1] == "publish":
    publish()
else:
    bodies = []
    binary = Path(sys.argv[1]).resolve()
    script = Path(__file__).resolve()
    fixture = script.parents[2] / "crates/chronon-process/tests/fixtures/otel_tls.c"
    with tempfile.TemporaryDirectory() as d, ThreadingHTTPServer(("127.0.0.1", 0), Receiver) as server:
        subprocess.run(["cc", "-shared", "-fPIC", fixture, "-o", "otel_tls.so"], cwd=d, check=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            subprocess.run([binary, "run", "-r", "100", "-f", "pyroscope", "--otel-context",
                            "--pyroscope-service-name", "span-check", "--pyroscope-base-url",
                            f"http://127.0.0.1:{server.server_port}", "--", sys.executable, script, "publish"],
                           cwd=d, timeout=25, check=True)
        finally:
            server.shutdown()
    pairs = {pair for body in bodies for pair in decoded_labels(body)}
    print("Received trace and span IDs", pairs)
    assert pairs == {(b"01"*16, b"0b"*8), (b"02"*16, b"0c"*8), (None, None)}
