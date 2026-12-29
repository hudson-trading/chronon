use super::thread::GeckoFrame;
use super::*;
use chronon_model::{FrameInfo, FrameList};

#[test]
fn spool_batches_exact_observations_and_keeps_deferred_runs_compact() {
    let dir = tempfile::tempdir().unwrap();
    let mut collector = GeckoCollector::with_options(
        dir.path().join("profile.json"),
        0,
        None,
        GeckoOptions::default(),
    )
    .unwrap();
    let stack = FrameList::owned(vec![FrameInfo::synthetic("sleep")]);
    let mut times: Vec<u64> = (0..3000).map(|i| i * 1000 + i % 7).collect();
    // Exercise both an offset wider than u32 and a backward clock step.
    times.extend([u64::from(u32::MAX) + 10_000_000, 0, 0, 5]);
    for &time in &times {
        collector
            .collect(0, 1, time, &stack, ThreadStatus::empty())
            .unwrap();
    }
    let run = SampleRun {
        first_timestamp_us: 1000,
        last_timestamp_us: 999_999_999,
        count: 1_000_000,
        status: ThreadStatus::empty(),
    };
    collector.collect_run(0, 1, run, &stack).unwrap();
    collector.flush_thread_spools().unwrap();

    let spool = collector.threads[&ThreadKey::new(0, 1)]
        .spool
        .as_ref()
        .unwrap();
    let mut observed = Vec::new();
    let mut counts = Vec::new();
    spool
        .for_each_record(|record| {
            counts.push(record.count());
            if record.count() != run.count {
                observed.extend(record.timestamps());
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(observed, times);
    assert_eq!(counts, [1025, 1025, 950, 1, 3, run.count]);
}

#[test]
fn table_writers_preserve_serialized_schema() {
    let mut thread = InternalThreadData::new(1, 7, false);
    let frame_args = || GeckoFrame {
        name_idx: StringIdx(1),
        file_idx: StringIdx(2),
        resource_name_idx: StringIdx(3),
        line: Some(10),
        column: None,
        func_line: Some(4),
        func_column: Some(5),
        address: Some(99),
        category: Category::Python,
    };

    assert_eq!(
        thread.intern_stack_frame(frame_args(), None).unwrap(),
        StackIdx(0)
    );
    assert_eq!(
        thread.intern_stack_frame(frame_args(), None).unwrap(),
        StackIdx(0)
    );
    thread
        .add_marker(
            StringIdx(4),
            1.5,
            2.5,
            Category::Gil,
            InternalMarkerData {
                marker_type: "GIL",
                duration: 1.25,
                tid: 7,
            },
        )
        .unwrap();

    let mut output = Vec::new();
    GeckoCollector::write_stack_table(&mut output, &thread).unwrap();
    GeckoCollector::write_frame_table(&mut output, &thread).unwrap();
    GeckoCollector::write_func_table(&mut output, &thread).unwrap();
    GeckoCollector::write_resource_table(&mut output, &thread).unwrap();
    GeckoCollector::write_markers_table(&mut output, &thread).unwrap();

    assert_eq!(
        String::from_utf8(output).unwrap(),
        concat!(
            r#""stackTable":{"frame":[0],"category":[1],"subcategory":[0],"prefix":[null],"length":1},"#,
            r#""frameTable":{"address":[99],"inlineDepth":[0],"category":[1],"subcategory":[0],"func":[0],"nativeSymbol":[null],"innerWindowID":[null],"implementation":[null],"line":[10],"column":[null],"optimizations":[null],"length":1},"#,
            r#""funcTable":{"name":[1],"isJS":[true],"relevantForJS":[true],"resource":[0],"fileName":[2],"lineNumber":[4],"columnNumber":[5],"length":1},"#,
            r#""resourceTable":{"lib":[null],"name":[3],"host":[null],"type":[1],"length":1},"#,
            r#""markers":{"name":[4],"startTime":[1.5],"endTime":[2.5],"phase":[1],"category":[4],"data":[{"type":"GIL","duration":1.25,"tid":7}],"length":1}}"#,
        )
    );
}

#[test]
fn finalized_markers_preserve_canonical_string_and_thread_order() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let output = std::env::temp_dir().join(format!(
        "chronon-gecko-marker-order-{}-{unique}.json",
        std::process::id()
    ));
    let mut collector = GeckoCollector::with_options(
        &output,
        0,
        std::num::NonZeroU64::new(1_000),
        GeckoOptions::default(),
    )
    .unwrap();

    collector
        .observe_thread_status(1, 7, ThreadStatus::HAS_EXCEPTION, 1.0)
        .unwrap();
    collector
        .observe_thread_status(2, 7, ThreadStatus::IN_GC, 1.0)
        .unwrap();
    collector.last_seen_time_ms = 2.0;
    collector.finalize_markers().unwrap();

    let strings: Vec<_> = collector
        .strings
        .strings
        .iter()
        .map(|string| string.as_ref())
        .collect();
    assert_eq!(
        strings,
        [
            "(root)",
            "No GIL",
            "Off CPU",
            "GC Collecting",
            "Has Exception",
            "No Exception",
        ]
    );

    let marker_names = |thread_key| {
        collector.threads[&thread_key]
            .data
            .marker_table
            .names()
            .iter()
            .map(|name| collector.strings.strings[u32::from(*name) as usize].as_ref())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        marker_names(ThreadKey::new(1, 7)),
        ["No GIL", "Off CPU", "Has Exception"]
    );
    assert_eq!(
        marker_names(ThreadKey::new(2, 7)),
        ["No GIL", "Off CPU", "GC Collecting", "No Exception"]
    );
}
