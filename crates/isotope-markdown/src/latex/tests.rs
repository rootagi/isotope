use super::*;

fn inline(src: &str) -> String {
    latex_to_unicode_inline(src).expect("within size limit")
}

fn display(src: &str) -> Vec<String> {
    latex_to_unicode_display(src).expect("within size limit")
}

#[test]
fn plain_expression_passes_through() {
    assert_eq!(inline("E = mc"), "E = mc");
}

