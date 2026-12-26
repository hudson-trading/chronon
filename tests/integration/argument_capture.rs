use super::support::*;
use crate::capture_args::format_argument_label;
use chronon::{FrameCacheConfig, PythonUnwinder, ThreadSelection, UnwinderConfig};
use chronon_unwind::FrameArgumentCapture;
use std::io::Write;

#[test]
fn argument_capture_reads_all_parameter_kinds_and_refreshes_values() {
    let (listener, port) = create_server_socket_ephemeral();
    let fixture = PythonFixture::spawn_script(&format!(
        r#"
import socket
sock = socket.socket()
sock.connect(('localhost', {port}))

def wait():
    sock.sendall(b'ready')
    sock.recv(1)

class Payload:
    def __init__(self):
        self.secret = 'must not be rendered'

class ListSubclass(list):
    pass

class Point(tuple):
    pass

class Worker:
    def process(self, label, /, count=2, *items, mode='slow', payload=None,
                custom_list=None, point=None, **options):
        hidden_local = 'must not be captured'
        def closure():
            return label, hidden_local
        while True:
            wait()
            label = 'second'
            count = None
            del count
            options['enabled'] = False

payload = Payload()
Worker().process(
    'first;line\n', 3, 7, mode='fast', payload=payload,
    custom_list=ListSubclass([1, 2]), point=Point((1, 2)),
    enabled=True, nested=payload,
)
"#
    ));
    let mut stream = accept_with_timeout(&listener).unwrap();
    wait_for_signal(&mut stream, b"ready").unwrap();
    let mut config = UnwinderConfig::default();
    config.python.frame_cache = Some(FrameCacheConfig::default());
    let mut unwinder = PythonUnwinder::with_config(fixture.pid(), config)
        .unwrap()
        .init(ThreadSelection::AllThreads)
        .unwrap();
    assert_eq!(captured_name(&mut unwinder), "Worker.process");
    unwinder.set_argument_capture(Some(FrameArgumentCapture::new(
        ["Worker.*", "wait"]
            .map(|pattern| pattern.parse().unwrap())
            .into(),
        format_argument_label,
    )));

    let first = captured_name(&mut unwinder);
    assert!(first.contains(r#"label="first;line\n""#), "{first}");
    for value in [
        "self=<Worker at 0x",
        "count=3",
        "items=(7,)",
        r#"mode="fast""#,
        "payload=<Payload at 0x",
        "custom_list=<ListSubclass at 0x",
        "point=<Point at 0x",
        r#"options={"enabled": True, "nested": <Payload at 0x"#,
    ] {
        assert!(first.contains(value), "missing {value}: {first}");
    }
    assert!(!first.contains("secret"), "{first}");
    assert!(!first.contains("hidden_local"), "{first}");
    assert!(!first.contains(['\n', '\x1b']), "{first}");

    stream.write_all(b"x").unwrap();
    wait_for_signal(&mut stream, b"ready").unwrap();
    let second = captured_name(&mut unwinder);
    assert!(second.contains(r#"label="second""#), "{second}");
    assert!(second.contains("count=<?>"), "{second}");
    assert!(second.contains(r#"options={"enabled": False,"#), "{second}");

    unwinder.set_argument_capture(None);
    let plain = captured_name(&mut unwinder);
    assert_eq!(plain, "Worker.process");

    unwinder.set_argument_capture(Some(FrameArgumentCapture::new(
        Vec::new(),
        format_argument_label,
    )));
    let hits_before = unwinder.frame_cache_stats().map(|stats| stats.hits);
    assert_eq!(captured_name(&mut unwinder), "Worker.process");
    if let Some(hits_before) = hits_before {
        assert!(
            unwinder.frame_cache_stats().unwrap().hits > hits_before,
            "empty selection should allow caller reuse"
        );
    }
}

fn captured_name(unwinder: &mut chronon::InitializedPythonUnwinder) -> String {
    retry_with_backoff(10, || {
        let trace = unwinder.get_stack_trace().map_err(|_| "sampling failed")?;
        let names: Vec<_> = trace
            .iter()
            .flat_map(|i| &i.threads)
            .flat_map(|t| t.stack.iter_all())
            .map(|f| f.func_name().to_string())
            .collect();
        assert!(
            names.iter().all(|name| !name.starts_with("<module>(")),
            "{names:?}"
        );
        if names.iter().any(|name| name.starts_with("Worker.process(")) {
            assert!(names.iter().any(|name| name == "wait()"), "{names:?}");
        }
        names
            .into_iter()
            .find(|name| name.starts_with("Worker.process"))
            .ok_or("missing Worker.process")
    })
    .unwrap()
}

#[test]
fn argument_capture_preserves_synthetic_import_frames() {
    let (listener, port) = create_server_socket_ephemeral();
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("captured_import.py"),
        format!(
            r#"
import socket, time
sock = socket.socket()
sock.connect(('localhost', {port}))
sock.sendall(b'ready')
time.sleep(10000)
"#
        ),
    )
    .unwrap();
    let fixture = PythonFixture::spawn_script(&format!(
        "import sys\nsys.path.insert(0, {:?})\nimport captured_import\n",
        directory.path().to_str().unwrap(),
    ));
    let mut stream = accept_with_timeout(&listener).unwrap();
    wait_for_signal(&mut stream, b"ready").unwrap();
    let mut config = UnwinderConfig::default();
    config.python.track_imports = true;
    config.python.frame_cache = Some(FrameCacheConfig::default());
    let mut unwinder = PythonUnwinder::with_config(fixture.pid(), config).unwrap();
    unwinder.set_argument_capture(Some(FrameArgumentCapture::new(
        vec!["*".parse().unwrap()],
        format_argument_label,
    )));
    let mut unwinder = unwinder.init(ThreadSelection::AllThreads).unwrap();
    let trace = unwinder.get_stack_trace().unwrap();
    let names: Vec<_> = trace
        .iter()
        .flat_map(|i| &i.threads)
        .flat_map(|t| t.stack.iter_all())
        .map(|f| f.func_name().to_owned())
        .collect();
    assert!(
        names.iter().any(|name| name == "<import captured_import>"),
        "{names:?}"
    );
    assert!(names.iter().any(|name| name == "<module>()"), "{names:?}");
}
