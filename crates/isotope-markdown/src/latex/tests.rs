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

#[test]
fn script_fallback_uses_parens() {
    // α has no superscript form, so the script falls back to ^(...)
    assert_eq!(inline("x^{\\alpha\\beta}"), "x^(αβ)");
    assert_eq!(inline("x^\\alpha"), "x^α");
    // q has no subscript form, so a single char stays ASCII with no parens
    assert_eq!(inline("a_q"), "a_q");
}

#[test]
fn wordlike_scripts_fall_back_to_parens() {
    // Text-family commands mark the atom as a word, so it is not rendered as a modifier-letter run
    // `pₜₒᵣₛₒ` is unreadable and gappy in many terminal fonts
    assert_eq!(inline("p_{\\text{torso}}"), "p_(torso)");
    assert_eq!(inline("z_{\\mathrm{draft}}"), "z_(draft)");
    assert_eq!(inline("x^{\\text{opt}}"), "x^(opt)");
    // 3+ letter runs read as words even without \text.
    assert_eq!(inline("x_{max}"), "x_(max)");
    assert_eq!(inline("z_{torso}"), "z_(torso)");
}

#[test]
fn indexlike_scripts_keep_unicode_forms() {
    // Runs of one or two letters are index juxtapositions, not words
    assert_eq!(inline("x_{ij}"), "xᵢⱼ");
    assert_eq!(inline("T_{i+1}"), "Tᵢ₊₁");
    assert_eq!(inline("n^{th}"), "nᵗʰ");
    assert_eq!(inline("\\sum_{i=0}^{2} \\gamma^{i}"), "∑ᵢ₌₀² γⁱ");
}

#[test]
fn boxed_renders_content_without_frame() {
    assert_eq!(inline("\\boxed{x = 1}"), "x = 1");
    assert_eq!(inline("\\boxed{\\mathcal{L}}"), "ℒ");
    assert_eq!(inline("\\fbox{done}"), "done");
    // Math typography applies inside \boxed (math mode)
    assert_eq!(inline("\\boxed{a - b}"), "a − b");
    // \fbox is text mode, so `-` stays a hyphen
    assert_eq!(inline("\\fbox{a-b}"), "a-b");
}

