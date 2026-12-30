//! Per-line styles for a diff: syntax colors from tree-sitter, and the
//! changed words of paired removed / added lines.
//!
//! The old side (context + removed lines) and the new side (context + added
//! lines) are highlighted as two texts: the whole file of each side, so that
//! a hunk that starts inside a string or a comment gets the right colors.
//! Without the file, the lines of the hunks make the text. Runs on the
//! background executor.

use std::ops::Range;
use std::path::Path;
use std::sync::Once;

use gpui_kit::HighlightStyle;
use gpui_kit::component::Rope;
use gpui_kit::component::highlighter::{
    GrammarConfig, HighlightTheme, LanguageRegistry, SyntaxHighlighter,
};
use similar::{Algorithm, DiffOp};

use crate::git::{self, DiffLine, FileDiff, LineKind, Repo};

/// Larger files get their colors from the lines of their hunks only.
pub const MAX_FILE_BYTES: u64 = 2_000_000;

/// Lines of one step of `highlight`.
const STEP_LINES: usize = 32;

pub type Spans = Vec<(Range<usize>, HighlightStyle)>;
/// Changed byte ranges of the old line and of the new line.
pub type WordRanges = (Vec<Range<usize>>, Vec<Range<usize>>);

#[derive(Default)]
pub struct DiffStyles {
    /// Syntax spans per diff line, byte ranges within the line.
    pub syntax: Vec<Spans>,
    /// Changed byte ranges per line, for removed and added lines.
    pub words: Vec<Vec<Range<usize>>>,
}

/// The text of the old side and of the new side of a file. None for a side
/// that does not exist or that could not be read.
pub type Texts = (Option<String>, Option<String>);

pub fn compute(file: &FileDiff, theme: &HighlightTheme, texts: &Texts) -> DiffStyles {
    DiffStyles {
        syntax: syntax(file, theme, texts),
        words: words(file),
    }
}

/// The texts of both sides of `file`, for the files that have colors. Git
/// does not store the new side of a diff against a worktree: with
/// `worktree`, that side is the file on disk.
pub fn texts(repo: &Repo, file: &FileDiff, worktree: Option<&Path>) -> Texts {
    if file.binary || language_for(&file.path).is_none() {
        return (None, None);
    }
    let (old, new) = file.blob_ids();
    let blob = |id: &str| -> Option<String> {
        if git::blob_size(repo, id).ok()? > MAX_FILE_BYTES {
            return None;
        }
        Some(String::from_utf8_lossy(&git::blob(repo, id).ok()?).into_owned())
    };
    let disk = |dir: &Path| -> Option<String> {
        let path = dir.join(&file.path);
        if std::fs::metadata(&path).ok()?.len() > MAX_FILE_BYTES {
            return None;
        }
        Some(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned())
    };
    // Each blob takes two runs of Git: read both sides at the same time.
    let (old, new) = std::thread::scope(|scope| {
        let old = old.map(|id| scope.spawn(move || blob(id)));
        let new = new.and_then(|id| match worktree {
            Some(dir) => disk(dir),
            None => blob(id),
        });
        (old.and_then(|old| old.join().ok().flatten()), new)
    });
    (old, new)
}

/// The tree-sitter language for a path, if the kit has its grammar.
pub fn language_for(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "makefile" | "gnumakefile" => return Some("make"),
        "cmakelists.txt" => return Some("cmake"),
        "cargo.lock" => return Some("toml"),
        ".bashrc" | ".zshrc" | ".profile" => return Some("bash"),
        ".bash_profile" | ".bash_login" | ".bash_logout" | ".bash_aliases" | ".zprofile"
        | ".zshenv" | ".zlogin" | ".zlogout" | ".envrc" | "pkgbuild" => return Some("bash"),
        "gemfile" | "rakefile" | "podfile" | "brewfile" | "vagrantfile" | "fastfile"
        | "config.ru" => return Some("ruby"),
        // Starlark, a dialect of Python.
        "tiltfile" => return Some("python"),
        "export_presets.cfg" | "override.cfg" => return Some("godot_resource"),
        "dockerfile" | "containerfile" => return Some("dockerfile"),
        _ => {}
    }
    if lower.starts_with("dockerfile.") || lower.starts_with("containerfile.") {
        return Some("dockerfile");
    }
    let ext = lower.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "json" | "jsonc" | "jsonl" | "ndjson" | "geojson" | "webmanifest" | "code-workspace"
        | "babelrc" | "ipynb" => "json",
        // Starlark files of Bazel are a dialect of Python.
        "py" | "pyi" | "pyw" | "bzl" | "bazel" | "star" => "python",
        "go" => "go",
        "rb" | "gemspec" | "podspec" | "rake" => "ruby",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "c" | "h" => "c",
        "m" | "mm" => "objc",
        "glsl" | "vert" | "frag" | "geom" | "comp" | "tesc" | "tese" => "glsl",
        // Unity and Unreal write their shaders in HLSL too.
        "hlsl" | "hlsli" | "fx" | "fxh" | "cginc" | "compute" | "usf" | "ush" => "hlsl",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "css" | "scss" => "css",
        "html" | "htm" => "html",
        "md" | "markdown" | "mdx" => "markdown",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "sh" | "bash" | "zsh" | "ksh" => "bash",
        "sql" => "sql",
        "lua" => "lua",
        "php" => "php",
        "scala" => "scala",
        "zig" => "zig",
        "ex" | "exs" => "elixir",
        "proto" => "proto",
        "graphql" | "gql" => "graphql",
        "svelte" => "svelte",
        "astro" => "astro",
        "erb" => "erb",
        "ejs" => "ejs",
        "cmake" => "cmake",
        "mk" => "make",
        "diff" | "patch" => "diff",
        "xml" | "plist" | "entitlements" | "xcscheme" | "xcworkspacedata" | "storyboard"
        | "xib" | "csproj" | "fsproj" | "vbproj" | "props" | "targets" | "nuspec" | "xaml"
        | "resx" | "xsd" | "xsl" | "xslt" | "svg" => "xml",
        "ini" | "cfg" | "editorconfig" | "gitconfig" | "gitmodules" | "desktop" => "ini",
        "dockerfile" | "containerfile" => "dockerfile",
        "gd" => "gdscript",
        "tscn" | "escn" | "tres" | "godot" | "import" | "gdextension" | "gdnlib" | "gdns" => {
            "godot_resource"
        }
        "gdshader" | "gdshaderinc" => "gdshader",
        _ => return None,
    })
}

/// Repair the grammars of the kit whose highlight queries are missing,
/// incomplete or do not compile: their files had no colors, or only a few.
/// Also add the grammars that the kit does not have. Call it before the
/// first highlight. Later calls do nothing.
pub fn register_languages() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let registry = LanguageRegistry::singleton();
        for config in repaired_languages(registry) {
            registry.register(&config.name.clone(), &config);
        }
    });
}

fn repaired_languages(registry: &LanguageRegistry) -> Vec<GrammarConfig> {
    let mut out = Vec::new();
    // The JavaScript query of the kit has no JSX tags.
    if let Some(mut js) = registry.language("javascript") {
        js.highlights = format!(
            "{}{}",
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            js.highlights
        )
        .into();
        out.push(js);
    }
    // The kit gives TSX only the TypeScript add-on query: no keywords,
    // strings or comments. Use the full TypeScript query, plus JSX.
    if let Some(ts) = registry.language("typescript") {
        out.push(GrammarConfig {
            name: "tsx".into(),
            language: Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
            highlights: format!(
                "{}{}",
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                ts.highlights
            )
            .into(),
            ..ts
        });
    }
    // The kit parses the inline text of all Markdown paragraphs, and all
    // between them, as one tree. That takes half a second for 500 KB, the
    // text past a limit gets no colors, and a `_` can pair with one of
    // another paragraph. Give each paragraph and table row its own tree:
    // then the kit parses most of them only when their lines are shown.
    if let Some(mut md) = registry.language("markdown") {
        md.injections = md
            .injections
            .replace("(#set! injection.combined)", "")
            .replace(
                "((inline) @",
                "([(inline) (pipe_table_header) (pipe_table_row)] @",
            )
            .into();
        out.push(md);
    }
    // The C++ query only adds to the C query.
    if let Some(mut cpp) = registry.language("cpp") {
        cpp.highlights = format!("{}{}", cpp.highlights, tree_sitter_c::HIGHLIGHT_QUERY).into();
        out.push(cpp);
    }
    let own = |name: &str, language: tree_sitter::Language, highlights: &str| {
        GrammarConfig::new(name, language, vec![], highlights, "", "")
    };
    // The Kotlin query of the kit names a node that its grammar lacks.
    out.push(own(
        "kotlin",
        tree_sitter_kotlin_sg::LANGUAGE.into(),
        tree_sitter_kotlin_sg::HIGHLIGHTS_QUERY,
    ));
    // The kit has no query for these.
    out.push(own(
        "swift",
        tree_sitter_swift::LANGUAGE.into(),
        tree_sitter_swift::HIGHLIGHTS_QUERY,
    ));
    out.push(own(
        "csharp",
        tree_sitter_c_sharp::LANGUAGE.into(),
        tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
    ));
    out.push(own(
        "cmake",
        tree_sitter_cmake::LANGUAGE.into(),
        tree_sitter_cmake::HIGHLIGHTS_QUERY,
    ));
    // The grammars of these come without a query. The query of the diff
    // grammar gives removed lines the keyword color, not a red.
    for (name, query) in [
        ("proto", PROTO_QUERY),
        ("graphql", GRAPHQL_QUERY),
        ("diff", DIFF_QUERY),
    ] {
        if let Some(language) = registry.language(name).and_then(|c| c.language) {
            out.push(own(name, language, query));
        }
    }
    // The kit has no grammar for the Godot files. Only the shader grammar
    // comes with a query.
    out.push(own(
        "gdscript",
        tree_sitter_gdscript::LANGUAGE.into(),
        GDSCRIPT_QUERY,
    ));
    out.push(own(
        "godot_resource",
        tree_sitter_godot_resource::LANGUAGE.into(),
        GODOT_RESOURCE_QUERY,
    ));
    out.push(own(
        "gdshader",
        tree_sitter_gdshader::LANGUAGE.into(),
        &without_variables(tree_sitter_gdshader::HIGHLIGHTS_QUERY),
    ));
    // The kit has no grammar for these. The Objective-C query adds to the
    // C query. Its pattern with `#has-ancestor?` would color each identifier
    // as a property: tree-sitter does not know that predicate of Neovim and
    // ignores it.
    let objc = from_neovim(&tree_sitter_objc::HIGHLIGHTS_QUERY.replace(OBJC_EDITOR_PATTERN, ""));
    out.push(own(
        "objc",
        tree_sitter_objc::LANGUAGE.into(),
        &without_variables(&format!("{objc}{}", tree_sitter_c::HIGHLIGHT_QUERY)),
    ));
    out.push(own(
        "xml",
        tree_sitter_xml::LANGUAGE_XML.into(),
        tree_sitter_xml::XML_HIGHLIGHT_QUERY,
    ));
    out.push(own(
        "ini",
        tree_sitter_ini::LANGUAGE.into(),
        tree_sitter_ini::HIGHLIGHTS_QUERY,
    ));
    out.push(own(
        "dockerfile",
        tree_sitter_containerfile::LANGUAGE.into(),
        tree_sitter_containerfile::HIGHLIGHTS_QUERY,
    ));
    // The GLSL query adds to the C query.
    let glsl = from_neovim(tree_sitter_glsl::HIGHLIGHTS_QUERY);
    out.push(own(
        "glsl",
        tree_sitter_glsl::LANGUAGE_GLSL.into(),
        &without_variables(&format!("{glsl}{}", tree_sitter_c::HIGHLIGHT_QUERY)),
    ));
    // The HLSL grammar extends the C++ grammar and comes without a query.
    out.push(own(
        "hlsl",
        tree_sitter_hlsl::LANGUAGE_HLSL.into(),
        &without_variables(&format!(
            "{HLSL_QUERY}{}{}",
            tree_sitter_cpp::HIGHLIGHT_QUERY,
            tree_sitter_c::HIGHLIGHT_QUERY
        )),
    ));
    out
}

/// `query` without its pattern that captures each identifier as a
/// variable. Gibbon gives variables no color, and the pattern comes before
/// the others: it took the identifiers from the later patterns. For
/// example, the built-ins `COLOR` and `UV` of a Godot shader had no color.
fn without_variables(query: &str) -> String {
    query
        .lines()
        .filter(|line| line.trim() != "(identifier) @variable")
        .collect::<Vec<_>>()
        .join("\n")
}

/// `query` of Neovim with the names that Gibbon colors: qualifiers,
/// storage classes and includes become keywords, methods become functions.
/// `#lua-match?` becomes `#match?`: the Lua patterns of these queries are
/// also regular expressions.
fn from_neovim(query: &str) -> String {
    [
        ("#lua-match?", "#match?"),
        ("@type.qualifier", "@keyword"),
        ("@storageclass", "@keyword"),
        ("@include", "@keyword"),
        ("@method", "@function"),
    ]
    .iter()
    .fold(query.to_string(), |q, (from, to)| q.replace(from, to))
}

/// The pattern of the Objective-C query that needs a predicate of Neovim.
const OBJC_EDITOR_PATTERN: &str =
    "((identifier) @property\n  (#has-ancestor? @property struct_declaration))";

const PROTO_QUERY: &str = r#"
[
  "syntax" "edition" "package" "import" "weak" "public" "option"
  "message" "enum" "oneof" "map" "extend" "extensions" "service" "rpc"
  "returns" "stream" "repeated" "optional" "required" "reserved" "to" "max"
] @keyword
[(key_type) (type) (message_name) (enum_name) (service_name)] @type
(rpc_name) @function
[(string) "\"proto2\"" "\"proto3\""] @string
(escape_sequence) @string.escape
[(int_lit) (float_lit)] @number
[(true) (false)] @boolean
(comment) @comment
["(" ")" "[" "]" "{" "}" "<" ">"] @punctuation.bracket
"#;

const GRAPHQL_QUERY: &str = r#"
[
  "query" "mutation" "subscription" "fragment" "on" "type" "interface"
  "union" "enum" "input" "scalar" "schema" "extend" "directive"
  "implements" "repeatable"
] @keyword
(named_type (name) @type)
(operation_definition (name) @function)
(fragment_name (name) @function)
(field (name) @property)
(field_definition (name) @property)
(argument (name) @attribute)
(variable) @variable
(directive "@" @attribute (name) @attribute)
[(string_value) (description)] @string
[(int_value) (float_value)] @number
(boolean_value) @boolean
[(null_value) (enum_value)] @constant
(comment) @comment
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
"#;

/// The nodes and words that HLSL adds to C++. The grammar parses a
/// `cbuffer` only inside a function: at the top of a file it reads the word
/// as a type name.
const HLSL_QUERY: &str = r#"
((type_identifier) @keyword (#any-of? @keyword "cbuffer" "tbuffer"))
[
  "cbuffer" "discard" "in" "out" "inout" "uniform" "groupshared" "shared"
  "row_major" "column_major" "nointerpolation" "noperspective" "linear"
  "centroid" "sample" "globallycoherent" "snorm" "unorm" "point" "line"
  "lineadj" "triangle" "triangleadj"
] @keyword
(qualifiers) @keyword
(cbuffer_specifier name: (_) @type)
(semantics (identifier) @attribute)
"#;

/// Patch files: added lines green, removed lines red.
const DIFF_QUERY: &str = r#"
[(addition) (new_file)] @string
[(deletion) (old_file)] @tag
(location) @attribute
(commit) @constant
(command) @keyword
"#;

/// GDScript of Godot 3 and 4. When two patterns capture the same node, the
/// kit keeps the capture of the match that tree-sitter returns first. That
/// is not always the earlier pattern: a pattern on a call or an attribute
/// can win over an earlier pattern on its identifier. So the roles by case,
/// such as `Vector2(1, 2)` and `Vector2.ZERO`, also have a pattern on the
/// parent node, before its general pattern.
const GDSCRIPT_QUERY: &str = r#"
((identifier) @variable.special (#any-of? @variable.special "self" "super"))
((identifier) @constant (#match? @constant "^[A-Z][A-Z0-9_]*$"))
((identifier) @type (#match? @type "^[A-Z]"))
(function_definition (name) @function)
(constructor_definition "_init" @function)
(signal_statement (name) @function)
((call (identifier) @type) (#match? @type "^[A-Z]"))
(call (identifier) @function)
(attribute_call (identifier) @function)
(base_call (identifier) @function)
(class_definition (name) @type)
(class_name_statement (name) @type)
(enum_definition (name) @type)
(type) @type
(const_statement (name) @constant)
(enumerator left: (identifier) @constant)
((attribute (_) . (identifier) @constant) (#match? @constant "^[A-Z][A-Z0-9_]*$"))
(attribute (_) . (identifier) @property)
(annotation "@" @attribute (identifier) @attribute)
[
  "if" "elif" "else" "for" "while" "match" "when" "break" "continue" "pass"
  "return" "func" "class" "class_name" "extends" "var" "const" "enum"
  "signal" "export" "onready" "setget" "set" "get" "await" "and" "or" "not"
  "in" "is" "as"
] @keyword
[(static_keyword) (remote_keyword) (breakpoint_statement)] @keyword
(string) @string
[(string_name) (node_path) (get_node)] @string.special.symbol
(escape_sequence) @string.escape
[(integer) (float)] @number
[(true) (false)] @boolean
(null) @constant
[(comment) (region_start) (region_end)] @comment
"->" @operator
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
"#;

/// The text format of Godot scenes, resources and project settings.
const GODOT_RESOURCE_QUERY: &str = r#"
(section . (identifier) @type)
(attribute . (identifier) @attribute)
(property (path) @property)
(constructor (identifier) @function)
(string) @string
[(integer) (float)] @number
[(true) (false)] @boolean
(null) @constant
(comment) @comment
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
"#;

fn syntax(file: &FileDiff, theme: &HighlightTheme, texts: &Texts) -> Vec<Spans> {
    let n = file.lines.len();
    let Some(lang) = language_for(&file.path) else {
        return vec![Vec::new(); n];
    };
    // Each side needs a parse of its whole file: do both at the same time.
    let (mut old, mut new) = std::thread::scope(|scope| {
        let old = scope.spawn(|| side_spans(file, Side::Old, texts.0.as_deref(), lang, theme));
        let new = side_spans(file, Side::New, texts.1.as_deref(), lang, theme);
        let old = old.join().unwrap_or_else(|_| vec![None; file.lines.len()]);
        (old, new)
    });
    (0..n)
        .map(|i| new[i].take().or_else(|| old[i].take()).unwrap_or_default())
        .collect()
}

#[derive(Clone, Copy)]
enum Side {
    Old,
    New,
}

impl Side {
    /// The number of `line` in the file of this side, when the line is on
    /// this side.
    fn line_no(self, line: &DiffLine) -> Option<u32> {
        match (self, line.kind) {
            (Side::Old, LineKind::Context | LineKind::Del) => line.old_no,
            (Side::New, LineKind::Context | LineKind::Add) => line.new_no,
            _ => None,
        }
    }
}

/// The spans of the lines of one side, from the whole file when `text`
/// agrees with the diff, else from the lines of the hunks.
fn side_spans(
    file: &FileDiff,
    side: Side,
    text: Option<&str>,
    lang: &str,
    theme: &HighlightTheme,
) -> Vec<Option<Spans>> {
    text.and_then(|t| file_spans(file, side, t, lang, theme))
        .unwrap_or_else(|| hunk_spans(file, side, lang, theme))
}

/// None when a line of the diff is not in `text`: the file changed after
/// the diff, or its bytes are not UTF-8.
fn file_spans(
    file: &FileDiff,
    side: Side,
    text: &str,
    lang: &str,
    theme: &HighlightTheme,
) -> Option<Vec<Option<Spans>>> {
    let mut lines = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        let body = line.strip_suffix('\r').unwrap_or(line);
        lines.push(at..at + body.len());
        at += line.len() + 1;
    }
    let mut found = Vec::with_capacity(file.lines.len());
    for line in &file.lines {
        let range = match side.line_no(line) {
            Some(no) => {
                let range = lines.get((no as usize).checked_sub(1)?)?.clone();
                // The diff shows a tab as four spaces.
                if text[range.clone()].replace('\t', "    ") != line.text {
                    return None;
                }
                Some(range)
            }
            None => None,
        };
        found.push(range);
    }
    let styles = highlight(lang, text, theme, found.iter().flatten());
    Some(
        found
            .into_iter()
            .map(|range| range.map(|r| widen_tabs(&text[r.clone()], slice(&styles, r))))
            .collect(),
    )
}

/// `spans` of `line`, moved to where they are once each tab is four spaces.
fn widen_tabs(line: &str, spans: Spans) -> Spans {
    if !line.contains('\t') {
        return spans;
    }
    let at = |i: usize| i + 3 * line.as_bytes()[..i].iter().filter(|&&b| b == b'\t').count();
    spans
        .into_iter()
        .map(|(r, style)| (at(r.start)..at(r.end), style))
        .collect()
}

/// The spans of the lines of one side, from the text of its hunks alone.
fn hunk_spans(
    file: &FileDiff,
    side: Side,
    lang: &str,
    theme: &HighlightTheme,
) -> Vec<Option<Spans>> {
    let mut text = String::new();
    let mut at = Vec::with_capacity(file.lines.len());
    for line in &file.lines {
        at.push(side.line_no(line).map(|_| push_line(&mut text, &line.text)));
        // Hunks are not adjacent: a blank line keeps them apart.
        if line.kind == LineKind::Hunk {
            text.push('\n');
        }
    }
    let styles = highlight(lang, &text, theme, at.iter().flatten());
    at.into_iter()
        .map(|range| range.map(|r| slice(&styles, r)))
        .collect()
}

fn push_line(buf: &mut String, line: &str) -> Range<usize> {
    let start = buf.len();
    buf.push_str(line);
    let end = buf.len();
    buf.push('\n');
    start..end
}

/// The spans of the lines `shown` of `text`, which go from top to bottom.
/// All of `text` counts for the parser, but only these lines get spans.
fn highlight<'a>(
    lang: &str,
    text: &str,
    theme: &HighlightTheme,
    shown: impl Iterator<Item = &'a Range<usize>>,
) -> Spans {
    let steps = steps(shown);
    if steps.is_empty() {
        return vec![];
    }
    let mut h = SyntaxHighlighter::new(lang);
    h.update(None, &Rope::from(text), None);
    steps
        .iter()
        .flat_map(|step| step_spans(&h, step, theme))
        .collect()
}

/// The spans of `step`. One call of the kit parses only a part of the
/// Markdown paragraphs in it, so ask until no more spans come.
fn step_spans(h: &SyntaxHighlighter, step: &Range<usize>, theme: &HighlightTheme) -> Spans {
    let mut spans = h.styles(step, theme);
    loop {
        let more = h.styles(step, theme);
        if more.len() == spans.len() {
            return more;
        }
        spans = more;
    }
}

/// Join lines that follow each other, up to `STEP_LINES`.
fn steps<'a>(lines: impl Iterator<Item = &'a Range<usize>>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut n = 0;
    for line in lines {
        match out.last_mut() {
            // The end of a line has one or two bytes.
            Some(step) if n < STEP_LINES && line.start <= step.end + 2 => {
                step.end = line.end;
                n += 1;
            }
            _ => {
                out.push(line.clone());
                n = 1;
            }
        }
    }
    out
}

/// The spans inside `at`, relative to its start. `styles` is sorted and
/// does not overlap.
fn slice(styles: &Spans, at: Range<usize>) -> Spans {
    let first = styles.partition_point(|(r, _)| r.end <= at.start);
    styles[first..]
        .iter()
        .take_while(|(r, _)| r.start < at.end)
        .filter_map(|(r, style)| {
            let (a, b) = (r.start.max(at.start), r.end.min(at.end));
            (a < b && *style != HighlightStyle::default())
                .then(|| ((a - at.start)..(b - at.start), *style))
        })
        .collect()
}

/// Pair each run of removed lines with the added lines after it, line by
/// line, and mark the words that differ.
fn words(file: &FileDiff) -> Vec<Vec<Range<usize>>> {
    let lines = &file.lines;
    let n = lines.len();
    let mut out = vec![Vec::new(); n];
    let mut i = 0;
    while i < n {
        if lines[i].kind != LineKind::Del {
            i += 1;
            continue;
        }
        let dels = i;
        while i < n && lines[i].kind == LineKind::Del {
            i += 1;
        }
        let adds = i;
        while i < n && lines[i].kind == LineKind::Add {
            i += 1;
        }
        for k in 0..(adds - dels).min(i - adds) {
            let (o, a) = (dels + k, adds + k);
            if let Some((old, new)) = changed_words(&lines[o].text, &lines[a].text) {
                out[o] = old;
                out[a] = new;
            }
        }
    }
    out
}

/// Words, runs of spaces, and single punctuation characters.
fn tokens(s: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let class = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let k = class(c);
        let mut end = start + c.len_utf8();
        if k != 2 {
            while let Some(&(i, next)) = chars.peek() {
                if class(next) != k {
                    break;
                }
                end = i + next.len_utf8();
                chars.next();
            }
        }
        out.push(start..end);
    }
    out
}

/// Changed ranges in both lines, or None when the lines share too little
/// for a word diff to help.
pub fn changed_words(old: &str, new: &str) -> Option<WordRanges> {
    let (ot, nt) = (tokens(old), tokens(new));
    let ow: Vec<&str> = ot.iter().map(|r| &old[r.clone()]).collect();
    let nw: Vec<&str> = nt.iter().map(|r| &new[r.clone()]).collect();
    let ops = similar::capture_diff_slices(Algorithm::Myers, &ow, &nw);
    let (mut o, mut n) = (Vec::new(), Vec::new());
    let mut same = 0;
    let span = |t: &[Range<usize>], at: usize, len: usize| t[at].start..t[at + len - 1].end;
    for op in ops {
        match op {
            DiffOp::Equal { old_index, len, .. } => {
                same += span(&ot, old_index, len).len();
            }
            DiffOp::Delete {
                old_index, old_len, ..
            } => o.push(span(&ot, old_index, old_len)),
            DiffOp::Insert {
                new_index, new_len, ..
            } => n.push(span(&nt, new_index, new_len)),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                o.push(span(&ot, old_index, old_len));
                n.push(span(&nt, new_index, new_len));
            }
        }
    }
    let longest = old.trim().len().max(new.trim().len()).max(1);
    if same * 10 < longest * 4 || (o.is_empty() && n.is_empty()) {
        return None;
    }
    Some((o, n))
}

#[cfg(test)]
mod tests {
    use super::{changed_words, language_for};
    use gpui_kit::HighlightStyle;
    use gpui_kit::component::highlighter::{HighlightTheme, LanguageRegistry};

    /// The text of the colored spans of `text`.
    fn colored(lang: &str, text: &str) -> Vec<String> {
        super::register_languages();
        let theme = HighlightTheme::default_dark();
        super::highlight(lang, text, &theme, std::iter::once(&(0..text.len())))
            .into_iter()
            .filter(|(_, style)| *style != HighlightStyle::default())
            .map(|(r, _)| text[r].to_string())
            .collect()
    }

    #[test]
    fn repaired_queries_compile() {
        super::register_languages();
        let registry = LanguageRegistry::singleton();
        for config in super::repaired_languages(registry) {
            let source = format!(
                "{}{}{}",
                config.injections, config.locals, config.highlights
            );
            let query = tree_sitter::Query::new(config.language.as_ref().unwrap(), &source);
            assert!(query.is_ok(), "{}: {:?}", config.name, query.err());
        }
    }

    #[test]
    fn every_language_has_colors() {
        let samples = [
            (
                "web/App.tsx",
                "export function App() { return <div>\"hi\"</div>; } // c",
            ),
            (
                "web/App.jsx",
                "function App() { return <div>{1}</div>; } // c",
            ),
            ("web/app.ts", "export const x: number = 1; // c"),
            ("src/main.rs", "fn main() {} // c"),
            ("main.cpp", "int main() { return 0; } // c"),
            ("main.c", "int main() { return 0; } // c"),
            ("Main.kt", "fun main() { val s = \"s\" } // c"),
            ("main.swift", "func main() { let s = \"s\" } // c"),
            ("Main.cs", "class A { void F() { string s = \"s\"; } } // c"),
            ("CMakeLists.txt", "set(A \"s\") # c"),
            ("api.proto", "message A { string s = 1; } // c"),
            ("schema.graphql", "query A { b(c: \"s\") { d } } # c"),
            ("main.go", "package main\nfunc main() {} // c"),
            ("main.py", "def f():\n    return 1  # c"),
            ("a.rb", "def f\n  1 # c\nend"),
            ("A.java", "class A { void f() {} } // c"),
            ("a.php", "<?php function f() { return 1; } // c"),
            ("A.scala", "object A { def f = \"s\" }"),
            ("a.lua", "local function f() return 1 end -- c"),
            ("a.zig", "pub fn main() void {} // c"),
            ("a.ex", "defmodule A do\nend # c"),
            ("a.sh", "f() { echo \"s\"; } # c"),
            ("a.sql", "SELECT a FROM b; -- c"),
            ("a.css", "a { color: red; } /* c */"),
            ("a.html", "<div class=\"a\"></div>"),
            ("a.json", "{\"a\": 1}"),
            ("a.toml", "a = \"s\" # c"),
            ("a.yaml", "a: \"s\" # c"),
            ("a.md", "# Title\n"),
            ("a.svelte", "<div class=\"a\"></div>"),
            ("a.astro", "<div class=\"a\"></div>"),
            ("a.erb", "<div><%= f %></div>"),
            ("a.ejs", "<div><%= f %></div>"),
            ("Makefile", "all: a.o"),
            ("player.gd", "func f():\n\treturn 1  # c"),
            ("main.tscn", "[node name=\"A\"]\n; c"),
            ("water.gdshader", "shader_type spatial; // c"),
            ("fix.patch", "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n"),
            ("main.m", "@interface A : NSObject\n@end // c"),
            ("a.xml", "<a b=\"c\"><!-- c --></a>"),
            ("a.ini", "[s]\nk = v\n; c"),
            ("Dockerfile", "FROM rust:1 AS build\nRUN echo \"s\" # c"),
            (
                "blur.frag",
                "void main() { gl_FragColor = vec4(1.0); } // c",
            ),
            ("lit.hlsl", "float4 main() : SV_Target { return 1; } // c"),
        ];
        for (path, text) in samples {
            let lang = language_for(path).unwrap();
            assert!(!colored(lang, text).is_empty(), "{path}: no colors");
        }
    }

    /// Each word of `roles` has the color of its capture name: the first
    /// time that the word occurs in `text`.
    fn assert_roles(lang: &str, text: &str, roles: &[(&str, &str)]) {
        let theme = HighlightTheme::default_dark();
        for (word, name) in roles {
            let want = theme.style(name).unwrap();
            assert_eq!(
                style_at(lang, text, word),
                want,
                "{lang}: {word} is not {name}"
            );
        }
    }

    /// The style of the first time that `word` occurs in `text`.
    fn style_at(lang: &str, text: &str, word: &str) -> HighlightStyle {
        super::register_languages();
        let theme = HighlightTheme::default_dark();
        let at = text.find(word).unwrap();
        super::highlight(lang, text, &theme, std::iter::once(&(0..text.len())))
            .into_iter()
            .find(|(r, _)| r.contains(&at))
            .map(|(_, style)| style)
            .unwrap_or_default()
    }

    #[test]
    fn gdscript_colors_by_role() {
        let text = "class_name Player\n\
                    @export var speed: float = MAX_SPEED\n\
                    func _ready() -> void:\n\
                    \tself.position = Vector2(1, 2)\n\
                    \tvelocity = Vector2.ZERO\n\
                    \tprint($Sprite, &\"hit\", \"s\")  # c\n";
        assert_roles(
            "gdscript",
            text,
            &[
                ("class_name", "keyword"),
                ("Player", "type"),
                ("export", "attribute"),
                ("float", "type"),
                ("MAX_SPEED", "constant"),
                ("func", "keyword"),
                ("_ready", "function"),
                ("self", "variable.special"),
                ("position", "property"),
                ("Vector2", "type"),
                ("ZERO", "constant"),
                ("print", "function"),
                ("$Sprite", "string.special.symbol"),
                ("&\"hit\"", "string.special.symbol"),
                ("\"s\"", "string"),
                ("# c", "comment"),
            ],
        );
    }

    #[test]
    fn godot_resource_colors_by_role() {
        let text = "[node name=\"Player\" parent=\".\"]\n\
                    position = Vector2(10, 20)\n\
                    visible = false\n\
                    ; c\n";
        assert_roles(
            "godot_resource",
            text,
            &[
                ("node", "type"),
                ("name", "attribute"),
                ("\"Player\"", "string"),
                ("position", "property"),
                ("Vector2", "function"),
                ("10", "number"),
                ("false", "boolean"),
                ("; c", "comment"),
            ],
        );
    }

    #[test]
    fn gdshader_colors_built_ins() {
        let text = "shader_type canvas_item;\n\
                    void fragment() {\n\
                    \tCOLOR = texture(TEXTURE, UV);\n\
                    }\n";
        assert_roles(
            "gdshader",
            text,
            &[
                ("shader_type", "keyword"),
                ("void", "type"),
                ("fragment", "function"),
                ("COLOR", "constant"),
                ("texture", "function"),
                ("UV", "constant"),
            ],
        );
    }

    #[test]
    fn objc_colors_by_role_and_leaves_variables_plain() {
        let text = "#import <Foundation/Foundation.h>\n\
                    @interface Point : NSObject\n\
                    @property int x;\n\
                    - (void)draw;\n\
                    @end\n\
                    int f(int v) { return v + MAX; } // c\n";
        assert_roles(
            "objc",
            text,
            &[
                ("#import", "keyword"),
                ("@interface", "keyword"),
                ("draw", "function"),
                ("int f", "type"),
                ("f(", "function"),
                ("return", "keyword"),
                ("MAX", "constant"),
                ("// c", "comment"),
            ],
        );
        // The pattern with `#has-ancestor?` colored each identifier.
        assert!(tree_sitter_objc::HIGHLIGHTS_QUERY.contains(super::OBJC_EDITOR_PATTERN));
        assert_eq!(style_at("objc", text, "v)"), HighlightStyle::default());
    }

    #[test]
    fn xml_ini_and_dockerfile_color_by_role() {
        assert_roles(
            "xml",
            "<plist version=\"1.0\"><key>A</key></plist>",
            &[
                ("plist", "tag"),
                ("version", "property"),
                ("\"1.0\"", "string"),
            ],
        );
        assert_roles(
            "ini",
            "[core]\nautocrlf = false\n; c\n",
            &[
                ("core", "type"),
                ("autocrlf", "property"),
                ("; c", "comment"),
            ],
        );
        assert_roles(
            "dockerfile",
            "FROM rust:1 AS build\nRUN echo \"s\"\n# c\n",
            &[
                ("FROM", "keyword"),
                ("AS", "keyword"),
                ("RUN", "keyword"),
                ("# c", "comment"),
            ],
        );
    }

    #[test]
    fn glsl_and_hlsl_color_by_role() {
        assert_roles(
            "glsl",
            "#version 450\n\
             uniform vec4 tint;\n\
             const int COUNT = 4;\n\
             void main() { gl_FragColor = texture(tex, uv) * tint; } // c\n",
            &[
                ("#version", "keyword"),
                ("uniform", "keyword"),
                ("vec4", "type"),
                ("COUNT", "constant"),
                ("main", "function"),
                ("texture", "function"),
                ("// c", "comment"),
            ],
        );
        assert_roles(
            "hlsl",
            "cbuffer Lights : register(b0) { float4 color; };\n\
             float4 main(in float2 uv : TEXCOORD0) : SV_Target {\n\
             \treturn color * MAX_GAIN; // c\n}\n",
            &[
                ("cbuffer", "keyword"),
                ("float4", "type"),
                ("main", "function"),
                ("in ", "keyword"),
                ("TEXCOORD0", "attribute"),
                ("SV_Target", "attribute"),
                ("return", "keyword"),
                ("MAX_GAIN", "constant"),
                ("// c", "comment"),
            ],
        );
    }

    #[test]
    fn markdown_colors_the_code_in_table_rows() {
        let text = "| Name | `head` |\n|---|---|\n| one | `cell` |\n";
        let all = colored("markdown", text);
        for code in ["`head`", "`cell`"] {
            assert!(all.iter().any(|t| t == code), "{code}: {all:?}");
        }
    }

    #[test]
    fn markdown_delimiters_do_not_pair_with_another_paragraph() {
        let all = colored("markdown", "one _a\n\ntwo b_\n");
        assert_eq!(all, Vec::<String>::new());
    }

    #[test]
    fn markdown_colors_the_end_of_a_long_file() {
        let text: String = (0..3000).map(|i| format!("word `code{i}`\n\n")).collect();
        let all = colored("markdown", &text);
        for code in ["`code0`", "`code600`", "`code2999`"] {
            assert!(all.iter().any(|t| t == code), "{code} has no color");
        }
    }

    #[test]
    fn the_shown_lines_alone_get_the_colors_of_the_whole_text() {
        super::register_languages();
        let theme = HighlightTheme::default_dark();
        let text = "```rust\nfn a() {}\nlet b = 1;\n```\n\n**bold** and `code`\n";
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.lines() {
            lines.push(at..at + line.len());
            at += line.len() + 1;
        }
        let of = |shown: &[std::ops::Range<usize>]| {
            super::highlight("markdown", text, &theme, shown.iter())
        };
        let all = of(&lines);
        for ix in [2, 5] {
            let (one, line) = (of(&lines[ix..=ix]), lines[ix].clone());
            let alone = super::slice(&one, line.clone());
            assert!(!alone.is_empty(), "line {ix} has no colors");
            assert_eq!(alone, super::slice(&all, line));
        }
    }

    #[test]
    fn steps_join_lines_that_follow_each_other() {
        // Two lines with "\r\n" between them, a gap, then one more line.
        let steps = super::steps([0..3, 5..8, 20..25].iter());
        assert_eq!(steps, [0..8, 20..25]);
        let many: Vec<_> = (0..40).map(|i| i * 10..i * 10 + 9).collect();
        assert_eq!(super::steps(many.iter()), [0..319, 320..399]);
    }

    #[test]
    fn patch_colors_added_and_removed_lines() {
        let text = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n";
        assert_roles(
            "diff",
            text,
            &[
                ("-old", "tag"),
                ("+new", "string"),
                ("@@ -1 +1 @@", "attribute"),
            ],
        );
    }

    #[test]
    fn tsx_colors_keywords_strings_comments_and_tags() {
        let words = colored(
            "tsx",
            "export function App(p: Props) { return <div className=\"a\">{p.x}</div>; } // c",
        );
        for word in ["export", "function", "return", "div", "\"a\"", "// c"] {
            assert!(words.iter().any(|w| w == word), "{word} in {words:?}");
        }
    }

    #[test]
    fn proto_colors_the_syntax_version() {
        let words = colored("proto", "syntax = \"proto3\";\n");
        assert_eq!(words, ["syntax", "\"proto3\""]);
    }

    /// The colored text of each line of `patch`, highlighted with `texts`.
    fn line_colors(patch: &str, texts: &super::Texts) -> Vec<Vec<String>> {
        super::register_languages();
        let file = &crate::git::parse_patch(patch)[0];
        let styles = super::compute(file, &HighlightTheme::default_dark(), texts);
        file.lines
            .iter()
            .zip(styles.syntax)
            .map(|(line, spans)| {
                spans
                    .into_iter()
                    .map(|(r, _)| line.text[r].to_string())
                    .collect()
            })
            .collect()
    }

    /// A hunk that starts inside a docstring.
    const DOCSTRING_PATCH: &str = "diff --git a/a.py b/a.py\nindex 1111111..2222222 100644\n\
        --- a/a.py\n+++ b/a.py\n@@ -3,2 +3,3 @@ def f():\n     in the string\n     \"\"\"\n\
        +    return 1\n";

    #[test]
    fn a_hunk_inside_a_string_gets_the_colors_of_the_file() {
        let old = "def f():\n    \"\"\"Doc.\n    in the string\n    \"\"\"\n";
        let new = format!("{old}    return 1\n");
        let lines = line_colors(DOCSTRING_PATCH, &(Some(old.into()), Some(new)));
        assert_eq!(lines[1], ["    in the string"]);
        // From the hunk alone, the closing quotes open a string.
        assert_ne!(line_colors(DOCSTRING_PATCH, &(None, None))[1], lines[1]);
        assert!(lines[3].iter().any(|w| w == "return"), "{:?}", lines[3]);
    }

    #[test]
    fn a_file_that_differs_from_the_diff_is_not_used() {
        let lines = line_colors(DOCSTRING_PATCH, &(None, Some("x = 1\n".into())));
        assert_eq!(lines, line_colors(DOCSTRING_PATCH, &(None, None)));
    }

    #[test]
    fn tabs_move_the_colors_of_the_file() {
        let patch = "diff --git a/a.py b/a.py\nindex 1111111..2222222 100644\n\
            --- a/a.py\n+++ b/a.py\n@@ -1,0 +1,1 @@\n+\tx = \"s\"\n";
        let lines = line_colors(patch, &(None, Some("\tx = \"s\"\n".into())));
        assert_eq!(lines[1], ["\"s\""]);
    }

    #[test]
    fn word_diff_marks_only_the_change() {
        let (o, n) = changed_words("let port = 8080;", "let port = 3000;").unwrap();
        assert_eq!(o, vec![11..15]);
        assert_eq!(n, vec![11..15]);
    }

    #[test]
    fn unrelated_lines_get_no_word_diff() {
        assert!(changed_words("fn main() {}", "// a comment about it").is_none());
    }

    #[test]
    fn languages_by_extension() {
        assert_eq!(language_for("src/app/mod.rs"), Some("rust"));
        assert_eq!(language_for("web/App.tsx"), Some("tsx"));
        assert_eq!(language_for("Makefile"), Some("make"));
        assert_eq!(language_for("scripts/player.gd"), Some("gdscript"));
        assert_eq!(language_for("scenes/main.tscn"), Some("godot_resource"));
        assert_eq!(language_for("project.godot"), Some("godot_resource"));
        assert_eq!(language_for("export_presets.cfg"), Some("godot_resource"));
        assert_eq!(language_for("water.gdshader"), Some("gdshader"));
        assert_eq!(
            language_for("addons/a/a.gdextension"),
            Some("godot_resource")
        );
        assert_eq!(language_for("fix.patch"), Some("diff"));
        assert_eq!(language_for("Gemfile"), Some("ruby"));
        assert_eq!(language_for("a.gemspec"), Some("ruby"));
        assert_eq!(language_for("notebook.ipynb"), Some("json"));
        assert_eq!(language_for(".bash_profile"), Some("bash"));
        assert_eq!(language_for("tools/defs.bzl"), Some("python"));
        assert_eq!(language_for("BUILD.bazel"), Some("python"));
        assert_eq!(language_for("Sources/App.m"), Some("objc"));
        assert_eq!(language_for("Info.plist"), Some("xml"));
        assert_eq!(language_for(".editorconfig"), Some("ini"));
        assert_eq!(language_for("Dockerfile"), Some("dockerfile"));
        assert_eq!(language_for("Dockerfile.dev"), Some("dockerfile"));
        assert_eq!(language_for("api.dockerfile"), Some("dockerfile"));
        assert_eq!(language_for("shaders/blur.frag"), Some("glsl"));
        assert_eq!(language_for("Shaders/Lit.hlsl"), Some("hlsl"));
        assert_eq!(language_for("Shaders/Common.cginc"), Some("hlsl"));
        assert_eq!(language_for("LICENSE"), None);
    }
}
