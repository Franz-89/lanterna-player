use super::*;

#[test]
fn file_names_are_sanitised() {
    assert_eq!(sanitize_file_name("a:b/c*d?"), "a_b_c_d_");
    assert_eq!(sanitize_file_name("  film.  "), "film");
    assert_eq!(sanitize_file_name(&"x".repeat(100)).len(), 60);
    assert_eq!(sanitize_file_name(""), "");
}
