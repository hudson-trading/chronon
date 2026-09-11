//! CLI configuration and profile labels for sampled Python arguments.

use chronon_unwind::{CallablePattern, FrameArgumentCapture};
use clap::Args;
use std::process::Command;

use super::output::CliDiagnostic;
use crate::profiler::unwinder::InitializedAnyUnwinder;

mod labels;

use super::value_render;
use labels::format_argument_label;

#[derive(Args, Clone, Default)]
/// CLI patterns and forwarding behavior for sampled argument capture.
pub(crate) struct ArgumentCaptureOptions {
    /// Append sampled arguments to matching Python frame names (repeatable).
    ///
    /// Match the qualified name, or FILE:QUALNAME to restrict by filename.
    /// Patterns support * and ?; quote them to prevent shell expansion.
    #[arg(
        long = "capture-args",
        id = "capture_args",
        value_name = "[FILE:]QUALNAME",
        conflicts_with = "native_only",
        help_heading = "Stack Unwinding"
    )]
    #[cfg_attr(target_os = "linux", arg(conflicts_with = "perf"))]
    patterns: Vec<CallablePattern>,
}

impl ArgumentCaptureOptions {
    /// Install argument capture on a Python or hybrid unwinder.
    pub(crate) fn configure(
        &self,
        unwinder: &mut InitializedAnyUnwinder,
    ) -> Result<(), CliDiagnostic> {
        if self.patterns.is_empty() {
            return Ok(());
        }
        unwinder
            .set_argument_capture(FrameArgumentCapture::new(
                self.patterns.clone(),
                format_argument_label,
            ))
            .map_err(|error| CliDiagnostic::error(error.to_string()))
    }

    /// Forward every pattern to a spawned `chronon run` subprocess.
    pub(crate) fn append_run_flags(&self, command: &mut Command) {
        for pattern in &self.patterns {
            command.arg("--capture-args").arg(pattern.to_string());
        }
    }
}
