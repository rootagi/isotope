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

