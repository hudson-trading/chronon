use super::thread::GeckoFrame;
use super::*;
use chronon_model::{FrameInfo, FrameList};

#[test]
fn idle_samples_keep_one_timestamped_row_per_sample() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("profile.gecko.json");
    let mut collector = GeckoCollector::with_options(
        &output,
        1_000_000,
        std::num::NonZeroU64::new(20_000),
        GeckoOptions::default(),
    )
    .unwrap();
    let stack = FrameList::owned(vec![FrameInfo::synthetic("sleep")]);
    for timestamp in [1_001_000, 1_021_000, 1_041_000, 1_061_000, 1_081_000] {
        collector
            .collect(0, 1, timestamp, &stack, ThreadStatus::empty())
            .unwrap();
    }
    Box::new(collector).finish().unwrap();

    let profile: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
    let samples = &profile["threads"][0]["samples"];
    assert_eq!(samples["length"], 5);
    assert_eq!(
        samples["timeDeltas"],
        serde_json::json!([1, 20, 20, 20, 20])
    );
    assert_eq!(samples["stack"], serde_json::json!([0, 0, 0, 0, 0]));
    assert!(samples["weight"].is_null());
}

#[test]
fn compressed_run_expands_to_one_timestamped_row_per_sample() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("profile.gecko.json");
    let mut collector = GeckoCollector::with_options(
        &output,
        1_000_000,
        std::num::NonZeroU64::new(1_000),
        GeckoOptions::default(),
    )
    .unwrap();
    let stack = FrameList::owned(vec![FrameInfo::synthetic("sleep")]);
    collector
        .collect_run(
            0,
            1,
            SampleRun {
                first_timestamp_us: 1_001_000,
                last_timestamp_us: 1_007_000,
                count: 4,
                status: ThreadStatus::empty(),
            },
            &stack,
        )
        .unwrap();
    Box::new(collector).finish().unwrap();

    let profile: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
    let samples = &profile["threads"][0]["samples"];
    assert_eq!(samples["length"], 4);
    assert_eq!(samples["timeDeltas"], serde_json::json!([1, 2, 2, 2]));
    assert_eq!(samples["stack"], serde_json::json!([0, 0, 0, 0]));
    assert!(samples["weight"].is_null());
}

#[test]
fn million_tick_run_stays_compact_in_spool_and_expands_during_serialization() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("profile.gecko.json");
    let start_timestamp_us = 1_000_000;
    let mut collector = GeckoCollector::with_options(
        &output,
        start_timestamp_us,
        std::num::NonZeroU64::new(1_000),
        GeckoOptions::default(),
    )
    .unwrap();
    let stack = FrameList::owned(vec![FrameInfo::synthetic("sleep")]);
    let run = SampleRun {
        first_timestamp_us: 1_001_000,
        last_timestamp_us: 1_000_999_999,
        count: 1_000_000,
        status: ThreadStatus::empty(),
    };
    collector.collect_run(0, 1, run, &stack).unwrap();
    collector.flush_thread_spools().unwrap();

    let thread = &collector.threads[&ThreadKey::new(0, 1)];
    let spool = thread.spool.as_ref().unwrap();
    let mut row_count = 0u64;
    let mut total_delta_us = 0u64;
    let record_count = spool
        .for_each_record(|record| {
            for delta_us in record.rows() {
                row_count += 1;
                total_delta_us = total_delta_us.saturating_add(delta_us);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(record_count, 1);
    assert_eq!(row_count, 1_000_000);
    assert_eq!(total_delta_us, run.last_timestamp_us - start_timestamp_us);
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
