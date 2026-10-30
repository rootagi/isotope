use super::*;

fn inline(src: &str) -> String {
    latex_to_unicode_inline(src).expect("within size limit")
}

