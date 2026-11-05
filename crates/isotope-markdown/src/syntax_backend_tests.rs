use std::path::Path;

use crate::syntax::test_syntect;
use crate::{MarkdownStyle, StreamingMarkdownRenderer, render_markdown_ratatui_full};

const CASES: &[(&str, &str)] = &[
    (
        "js",
        "const café = `hello ${'日本語'}`;\nconst node = <div>{café}</div>;\n",
    ),
    (
        "jsx",
        "export const App = () => <main title=\"😀\">Hello</main>;\n",
    ),
    (
        "tsx",
        "/* comment\ncontinued */\nexport const App = (p: {name: string}) => <div>{p.name}</div>;\n",
    ),
    (
        "html",
        "<script>const value = /a+b/giu;\n</script><style>body { color: red; }</style>\n",
    ),
    (
        "sh",
        "cat <<'EOF'\nhello 日本語\nEOF\nprintf '%s' \"done\"\n",
    ),
    ("ps1", "$name = \"café\"\nWrite-Output $name\n"),
    (
        "py",
        "value = \"\"\"multiline\n日本語\"\"\"\nprint(value)\n",
    ),
    (
        "rs",
        "fn main() { let value = \"naïve 😀\"; println!(\"{value}\"); }\n",
    ),
    ("cpp", "template<class T> T answer(T x) { return x + 1; }\n"),
    ("yaml", "name: café\nmessage: |\n  日本語\n  😀\n"),
    (
        "swift",
        "let s = \"\"\"\n{\"name\": \"buddy\"}\\(x)\n\"\"\"\n// MARK: after\n",
    ),
];

#[test]
fn syntax_backend_preserves_source_bytes() {
    let syntect = test_syntect();
    for &(extension, source) in CASES {
        for (variant, text) in [
            ("LF", source.to_owned()),
            ("CRLF", source.replace('\n', "\r\n")),
            ("trimmed", source.trim_end().to_owned()),
        ] {
            let path = format!("example.{extension}");
            let mut highlighter = syntect
                .highlight_lines_by_file_path(Path::new(&path))
                .unwrap();
            let mut reconstructed = String::new();
            for line in syntect::util::LinesWithEndings::from(&text) {
                for (_, segment) in highlighter
                    .highlight_line(line, &syntect.syntax_set)
                    .unwrap()
                {
                    reconstructed.push_str(segment);
                }
            }
            assert_eq!(text, reconstructed, "{extension}, variant={variant}");
        }
    }
}

