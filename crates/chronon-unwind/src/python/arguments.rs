//! Callable selection and argument capture for sampled Python frames.

use std::{fmt, str::FromStr};

use chronon_python_engine::objects::locals::LocalsReader;
use chronon_python_engine::offsets::PyDebugOffsets;
use chronon_python_engine::{CodeObjectAddr, FrameAddr, FrameInfo};

use super::FrameLocals;
use crate::ProcessMemory;

/// A validated qualified-name pattern, optionally restricted by filename.
/// `*` matches any characters and `?` matches one Unicode character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallablePattern {
    file: Option<String>,
    name: String,
}

impl FromStr for CallablePattern {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err("expected a qualified name or FILE:QUALNAME pattern".into());
        }
        let (file, name) = match value.rsplit_once(':') {
            Some((file, name)) if file.is_empty() || name.is_empty() => {
                return Err("FILE and QUALNAME must both be nonempty".into());
            }
            Some((file, name)) => (Some(file.to_owned()), name),
            None => (None, value),
        };
        Ok(Self {
            file,
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for CallablePattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
        }
        f.write_str(&self.name)
    }
}

impl CallablePattern {
    fn matches(&self, frame: &FrameInfo) -> bool {
        !frame.is_synthetic()
            && glob_matches(&self.name, &frame.func_name)
            && self.file.as_ref().is_none_or(|file| {
                glob_matches(file, &frame.file_name) || glob_matches(file, frame.basename())
            })
    }
}

/// Select Python frames and format their names using bounded argument previews.
/// The formatter runs only after a matching frame's arguments have been read.
pub struct FrameArgumentCapture {
    patterns: Vec<CallablePattern>,
    format: fn(&FrameInfo, &FrameLocals) -> String,
}

impl FrameArgumentCapture {
    /// Create a selector that rewrites matching frames with `format`.
    ///
    /// An empty pattern list disables capture when installed on an unwinder.
    pub fn new(
        patterns: Vec<CallablePattern>,
        format: fn(&FrameInfo, &FrameLocals) -> String,
    ) -> Self {
        Self { patterns, format }
    }

    /// Return whether no callable can match this selector.
    pub(crate) fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// Read and format arguments when `frame` matches a configured pattern.
    ///
    /// Capture is best effort. A remote read error or a frame-reuse race leaves
    /// the original function name unchanged.
    pub(crate) fn apply<P: ProcessMemory>(
        &self,
        handle: &P,
        offsets: &PyDebugOffsets,
        address: FrameAddr,
        code_object: CodeObjectAddr,
        frame: &mut FrameInfo,
    ) {
        if !self.patterns.iter().any(|pattern| pattern.matches(frame)) {
            return;
        }
        // A raced or unreadable frame keeps its ordinary name.
        if let Ok(arguments) = LocalsReader::read_arguments(handle, offsets, address, code_object) {
            frame.func_name = (self.format)(frame, &arguments).into();
        }
    }
}

/// Match the complete string. `?` consumes one Unicode character.
fn glob_matches(pattern: &str, value: &str) -> bool {
    let mut pattern = pattern.chars().peekable();
    let mut value = value.chars();
    let mut star = None;
    while let Some(ch) = value.next() {
        while pattern.peek() == Some(&'*') {
            pattern.next();
            // The star initially consumes nothing, including the current char.
            star = Some((pattern.clone(), value.clone()));
            if pattern.peek().is_none() {
                return true;
            }
        }
        match pattern.peek() {
            Some('?') => {
                pattern.next();
            }
            Some(expected) if *expected == ch => {
                pattern.next();
            }
            _ => {
                let Some((after_star, retry)) = &mut star else {
                    return false;
                };
                pattern = after_star.clone();
                value = retry.clone();
                if retry.next().is_none() {
                    return false;
                }
            }
        }
    }
    pattern.all(|ch| ch == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_qualified_names_and_optional_files() {
        let mut frame = FrameInfo::synthetic("Worker.process");
        frame.file_name = "/app/tasks.py".into();
        frame.basename_start = u32::MAX;
        for (pattern, expected) in [
            ("Worker.*", true),
            ("tasks.py:Worker.process", true),
            ("*/tasks.py:Worker.?rocess", true),
            ("other.py:*", false),
            ("process", false),
            ("*:Other.*", false),
        ] {
            let parsed: CallablePattern = pattern.parse().unwrap();
            assert_eq!(parsed.to_string(), pattern);
            assert_eq!(parsed.matches(&frame), expected, "{pattern}");
        }
        assert!(!"*"
            .parse::<CallablePattern>()
            .unwrap()
            .matches(&FrameInfo::synthetic("<GC>")));
    }

    #[test]
    fn wildcard_matching_is_anchored_and_unicode_aware() {
        for (pattern, value, expected) in [
            ("Worker.process", "Worker.process", true),
            ("process", "Worker.process", false),
            ("*.process", "Worker.process", true),
            ("*aab", "aaaab", true),
            ("a*b*c", "axybzc", true),
            ("a*b*c", "axybz", false),
            ("**", "", true),
            ("?", "é", true),
            ("*?", "é", true),
            ("*?", "", false),
        ] {
            assert_eq!(glob_matches(pattern, value), expected, "{pattern}: {value}");
        }
    }
}
