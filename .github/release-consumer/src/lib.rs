#[cfg(test)]
mod audit {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    struct Target(Child);

    impl Drop for Target {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn public_crate_apis() {
        use chronon_model::RemoteAddress;
        assert_eq!(
            RemoteAddress::new(24).checked_add(8).unwrap().as_usize(),
            32
        );
        assert!(RemoteAddress::new(usize::MAX).checked_add(1).is_none());
        assert!(!chronon_formats::opcodes::opcode_name(3, 13, 0)
            .unwrap()
            .is_empty());
        assert!(chronon_native_engine::NativeUnwindStopReason::MaxFrames.is_truncated());
        assert!(!chronon_native_engine::NativeUnwindStopReason::Complete.is_truncated());
        assert!(chronon_process::process_id_from_u32(u32::MAX).is_err());
        assert!(chronon_python_engine::constants::SIZEOF_THREAD_STATE > 0);
        let status = Command::new("sh").args(["-c", "exit 23"]).status().unwrap();
        assert_eq!(
            chronon_suspend::ProcessExit::from_exit_status(status),
            chronon_suspend::ProcessExit::Exited(23)
        );
        let stats = chronon_unwind::SampleErrorStats::default();
        let kind = chronon_unwind::SampleErrorKind::StackChunkReadFailure;
        stats.record(kind);
        assert_eq!(stats.get(kind), 1);
        assert_eq!(stats.total(), 1);
        #[cfg(target_os = "linux")]
        assert_eq!(
            chronon_perf::python_perf_map_path(12345),
            std::path::Path::new("/tmp/perf-12345.map")
        );
    }

    #[test]
    fn sampler_attaches_to_a_real_python_child() {
        let python = std::env::var_os("CHRONON_TEST_PYTHON").expect("CHRONON_TEST_PYTHON");
        let child = Command::new(python)
        .args(["-c", "import time\ndef audit_rust_sample():\n print('READY', flush=True)\n time.sleep(12)\naudit_rust_sample()\n"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
        let mut target = Target(child);
        let mut line = String::new();
        BufReader::new(target.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "READY");
        let pid = chronon_process::process_id_from_u32(target.0.id()).unwrap();
        assert!(chronon::is_python_process(pid).unwrap());
        let mut sampler =
            chronon::Sampler::attach(pid, chronon::SamplingOptions::default()).unwrap();
        assert_eq!(sampler.python_version().0, 3);
        let trace = sampler.sample().unwrap();
        assert!(trace
            .iter()
            .flat_map(|interpreter| &interpreter.threads)
            .flat_map(|thread| thread.stack.iter_all())
            .any(|frame| frame.display_name() == "audit_rust_sample"));
    }
}
