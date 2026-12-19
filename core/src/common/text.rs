//! Filling the `{name}` placeholders of the interface texts.

/// How [`format_template`] treats the template and the values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateMode {
    /// One left-to-right scan: a value is copied as it is and never searched for placeholders. A
    /// placeholder without a value stays in the text as written. Debug builds assert on a missing value
    /// and on an unclosed `{`, because the texts and their callers are both ours.
    SinglePass,
    /// One replacement per value, in the order of `values`: a value that contains the placeholder of a
    /// later value gets that placeholder replaced too, and a placeholder without a value stays as written.
    Sequential,
}

/// `template` with every `{name}` replaced by its value in `values`.
pub fn format_template(template: &str, values: &[(&str, &str)], mode: TemplateMode) -> String {
    match mode {
        TemplateMode::SinglePass => single_pass(template, values),
        TemplateMode::Sequential => {
            let mut out = template.to_string();
            for (name, value) in values {
                out = out.replace(&format!("{{{name}}}"), value);
            }
            out
        }
    }
}

fn single_pass(template: &str, values: &[(&str, &str)]) -> String {
    let mut rest = template;
    let mut output = String::with_capacity(rest.len());
    while let Some((literal, placeholder)) = rest.split_once('{') {
        output.push_str(literal);
        let Some((name, tail)) = placeholder.split_once('}') else {
            debug_assert!(false, "unclosed placeholder in {template:?}");
            output.push('{');
            output.push_str(placeholder);
            return output;
        };
        if let Some((_, value)) = values.iter().find(|(arg, _)| *arg == name) {
            output.push_str(value);
        } else {
            debug_assert!(
                false,
                "missing value for placeholder {name:?} in {template:?}"
            );
            output.push('{');
            output.push_str(name);
            output.push('}');
        }
        rest = tail;
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::TemplateMode::{Sequential, SinglePass};
    use super::*;

    #[test]
    fn named_placeholders_are_filled_in_both_modes() {
        for mode in [SinglePass, Sequential] {
            assert_eq!(
                format_template("{a}: {b} of {a}", &[("a", "x"), ("b", "2")], mode),
                "x: 2 of x"
            );
            assert_eq!(
                format_template("no placeholders", &[("a", "x")], mode),
                "no placeholders"
            );
            assert_eq!(format_template("", &[], mode), "");
            assert_eq!(format_template("{a}", &[("a", "")], mode), "");
        }
    }

    #[test]
    fn single_pass_never_looks_inside_a_value() {
        assert_eq!(
            format_template("{a} {b}", &[("a", "{b}"), ("b", "2")], SinglePass),
            "{b} 2"
        );
    }

    #[test]
    fn sequential_replaces_a_placeholder_brought_in_by_an_earlier_value() {
        assert_eq!(
            format_template("{a} {b}", &[("a", "{b}"), ("b", "2")], Sequential),
            "2 2"
        );
        assert_eq!(
            format_template("{a} {b}", &[("b", "2"), ("a", "{b}")], Sequential),
            "{b} 2"
        );
    }

    #[test]
    fn sequential_keeps_unknown_and_unclosed_placeholders() {
        assert_eq!(
            format_template("{a} {z} {", &[("a", "1")], Sequential),
            "1 {z} {"
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "missing value")]
    fn single_pass_asserts_on_a_missing_value_in_debug() {
        let _ = format_template("{a}", &[], SinglePass);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "unclosed placeholder")]
    fn single_pass_asserts_on_an_unclosed_brace_in_debug() {
        let _ = format_template("a {b", &[], SinglePass);
    }
}
