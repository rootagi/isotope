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

#[test]
fn superscripts_map_to_unicode() {
    assert_eq!(inline("E = mc^2"), "E = mc²");
    assert_eq!(inline("x^{10}"), "x¹⁰");
    assert_eq!(inline("e^{-x}"), "e⁻ˣ");
    assert_eq!(inline("x^T"), "xᵀ");
}

#[test]
fn subscripts_map_to_unicode() {
    assert_eq!(inline("a_1 + a_2"), "a₁ + a₂");
    assert_eq!(inline("x_{ij}"), "xᵢⱼ");
}

