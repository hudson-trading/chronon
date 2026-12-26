//! Format sampled arguments as bounded, single-frame profile labels.

use chronon_python_engine::FrameInfo;
use chronon_unwind::FrameLocals;

use super::value_render::Formatter;

/// Append bounded, uncolored argument previews to a sampled function name.
///
/// The combined argument list uses at most 1024 characters. Individual values
/// use at most 128 characters, and omitted bindings produce a trailing `...`.
pub(super) fn format_argument_label(frame: &FrameInfo, arguments: &FrameLocals) -> String {
    const ARGUMENT_BUDGET: usize = 1024;
    const VALUE_BUDGET: usize = 128;
    let mut out = frame.func_name.to_string();
    out.push('(');
    let mut remaining = ARGUMENT_BUDGET;
    let mut formatter = Formatter::new(false, 64 * 1024, 64 * 1024);
    let mut has_rendered_binding = false;
    let mut omitted = arguments.truncated();
    for (i, binding) in arguments.variables().iter().enumerate() {
        let separator = if has_rendered_binding { ", " } else { "" };
        let name = formatter.name(binding.name(), 64).styled;
        let more = i + 1 < arguments.variables().len() || arguments.truncated();
        let omitted_suffix = if more { ", ...".len() } else { 0 };
        let fixed_width = separator.len() + name.chars().count() + 1;
        if fixed_width + omitted_suffix > remaining {
            omitted = true;
            break;
        }
        let value = formatter.value(binding.value(), VALUE_BUDGET).styled;
        if formatter.exhausted() {
            omitted = true;
            break;
        }
        let required = fixed_width + value.chars().count();
        if required + omitted_suffix > remaining {
            omitted = true;
            break;
        }
        remaining -= required;
        out.push_str(separator);
        out.push_str(&name);
        out.push('=');
        out.push_str(&value);
        has_rendered_binding = true;
    }
    if omitted {
        if has_rendered_binding {
            out.push_str(", ");
        }
        out.push_str("...");
    }
    out.push(')');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronon_python_engine::preview::{CapturedPart, CapturedValue, MissingData, SimpleValue};
    use chronon_python_engine::Variable;

    fn binding(name: impl Into<String>, value: SimpleValue) -> Variable {
        Variable::new(
            CapturedPart::complete(name.into().into()),
            CapturedValue::simple(value),
            true,
        )
    }

    #[test]
    fn argument_labels_escape_controls_and_preserve_separators() {
        let variables = vec![binding(
            "key;part",
            SimpleValue::Addr {
                type_name: CapturedPart::complete(b"Type\n\r\t;name\x1b[31m".to_vec()),
                addr: 0x1234,
            },
        )];
        let arguments = FrameLocals::new(false, MissingData::None, variables);
        let label = format_argument_label(&FrameInfo::synthetic("worker"), &arguments);
        assert_eq!(
            label,
            r"worker(key;part=<Type\n\r\t;name\x1b[31m at 0x1234>)"
        );
    }

    #[test]
    fn argument_label_budget_includes_control_escapes() {
        let mut variables = Vec::new();
        for _ in 0..5 {
            variables.push(binding(
                "argument".repeat(8),
                SimpleValue::Addr {
                    type_name: CapturedPart::complete(vec![0x1b; 200]),
                    addr: 1,
                },
            ));
        }
        variables.push(binding("x", SimpleValue::Int(1)));
        let arguments = FrameLocals::new(false, MissingData::None, variables);
        let label = format_argument_label(&FrameInfo::synthetic("worker"), &arguments);
        assert!(
            label.chars().count() <= "worker()".len() + 1024,
            "{} characters",
            label.chars().count()
        );
        assert!(label.ends_with(", x=1)"), "{label}");
    }

    #[test]
    fn argument_labels_bound_large_values_without_color() {
        let mut variables = Vec::new();
        for i in 0..100 {
            variables.push(binding(
                format!("value_{i}"),
                SimpleValue::Str(CapturedPart::complete("x".repeat(10000).into())),
            ));
        }
        let arguments = FrameLocals::new(false, MissingData::None, variables);
        let label = format_argument_label(&FrameInfo::synthetic("worker"), &arguments);
        assert!(label.len() < 1200, "label has {} bytes", label.len());
        assert!(label.ends_with(", ...)"), "{label}");
        assert!(!label.contains('\x1b'));
    }
}
