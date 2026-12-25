//! 识别用户拖入或粘贴的内容，并给出要新建的文件。这里只读取，写入见 `inbox`。

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Error, Result, html,
    workspace::{EntryKind, Workspace},
};

/// 一次最多收藏的文件数。
pub const MAX_ITEMS: usize = 500;
pub const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_NAME: usize = 80;
const MAX_TITLE: usize = 40;

/// 操作系统交来的原始内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Files(Vec<PathBuf>),
    Url(String),
    Text {
        text: String,
        /// 网页中选中的片段，用于保留格式。
        html: Option<String>,
        /// 来源网页，由浏览器提供。
        origin: Option<String>,
    },
    Image {
        extension: &'static str,
        bytes: Vec<u8>,
    },
}

/// 收件箱中要新建的一个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
    Url(String),
}

/// 识别结果。文件夹要由用户决定是打开还是导入。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Intake {
    pub items: Vec<Item>,
    pub folders: Vec<PathBuf>,
    /// 没有收藏的内容与原因。
    pub skipped: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FolderFiles {
    pub name: String,
    /// 相对文件夹的路径，按显示顺序排列。
    pub files: Vec<PathBuf>,
    /// 没有跟随的链接数。
    pub links: usize,
}

impl Payload {
    /// 文本只有一个网址时视为网址。
    pub fn text(text: String, page: Option<(String, Option<String>)>) -> Self {
        match as_url(&text) {
            Some(url) => Self::Url(url.to_owned()),
            None => {
                let (html, origin) = page.unzip();
                let origin = origin.flatten();
                // 代码编辑器也提供 HTML，但缩进依赖样式，转换后会丢失；它们不提供来源。
                let html = html.filter(|_| origin.is_some());
                Self::Text { text, html, origin }
            }
        }
    }
}

/// 读取文件类型，不跟随链接，不读取文件内容。
pub fn inspect(payload: Payload, inbox: &Path) -> Result<Intake> {
    let mut intake = Intake::default();
    match payload {
        Payload::Url(url) => intake.items.push(Item {
            name: format!("{}.md", url_title(&url)),
            source: Source::Url(url),
        }),
        Payload::Image { extension, bytes } => intake.items.push(Item {
            name: format!("图片.{extension}"),
            source: Source::Bytes(bytes),
        }),
        Payload::Text { text, html, origin } => {
            if text.trim().is_empty() {
                return Err(Error::Capture("没有可以收藏的文字".into()));
            }
            if text.len() > MAX_TEXT_BYTES {
                return Err(Error::Capture("文字超过 16 MiB，没有收藏".into()));
            }
            let markdown = html
                .filter(|html| html.len() <= MAX_TEXT_BYTES)
                .and_then(|html| html::fragment(&html, origin.as_deref()))
                .filter(|markdown| !markdown.is_empty());
            let content = markdown.as_deref().unwrap_or(&text);
            intake.items.push(Item {
                name: format!("{}.md", text_title(&text)),
                source: Source::Bytes(note(content, origin.as_deref()).into_bytes()),
            });
        }
        Payload::Files(paths) => {
            if paths.len() > MAX_ITEMS {
                return Err(too_many());
            }
            for path in paths {
                inspect_path(path, inbox, &mut intake);
            }
        }
    }
    Ok(intake)
}

fn inspect_path(path: PathBuf, inbox: &Path, intake: &mut Intake) {
    let shown = path.display();
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) => return intake.skipped.push(format!("{shown}：{error}")),
    };
    if metadata.file_type().is_symlink() {
        intake
            .skipped
            .push(format!("{shown}：不跟随符号链接或目录联接"));
    } else if metadata.is_dir() {
        intake.folders.push(path);
    } else if is_in(&path, inbox) {
        intake.skipped.push(format!("{shown}：已经在收件箱中"));
    } else {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        intake.items.push(Item {
            name: file_name(&name),
            source: Source::File(path),
        });
    }
}

/// 列出要导入的文件，不含隐藏文件与 `excluded`。
pub fn scan_folder(folder: &Path, inbox: &Path, excluded: Vec<String>) -> Result<FolderFiles> {
    if is_in(folder, inbox) || is_in(inbox, folder) {
        return Err(Error::Capture(
            "文件夹与收件箱互相包含，不能导入；可以作为工作区打开".into(),
        ));
    }
    let workspace = Workspace::open(folder, excluded)?;
    let mut result = FolderFiles {
        name: file_name(&workspace.name()),
        files: Vec::new(),
        links: 0,
    };
    let mut pending = vec![workspace.root().to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in workspace.list(&directory)? {
            match entry.kind {
                EntryKind::Link => result.links += 1,
                EntryKind::Directory => pending.push(entry.path),
                EntryKind::Markdown | EntryKind::File => {
                    if result.files.len() == MAX_ITEMS {
                        return Err(too_many());
                    }
                    let relative = entry.path.strip_prefix(workspace.root());
                    result
                        .files
                        .push(relative.unwrap_or(&entry.path).to_owned());
                }
            }
        }
    }
    result.files.sort();
    Ok(result)
}

fn too_many() -> Error {
    Error::Capture(format!("一次最多收藏 {MAX_ITEMS} 个文件，没有保存任何内容"))
}

fn is_in(path: &Path, directory: &Path) -> bool {
    match (path.canonicalize(), directory.canonicalize()) {
        (Ok(path), Ok(directory)) => path.starts_with(directory),
        _ => path.starts_with(directory),
    }
}

/// 把不可信的名称变成一个可用的 Windows 文件名，保留扩展名。
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            character if character.is_control() || is_invisible(character) => ' ',
            character => character,
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches(['.', ' ']);
    let (stem, extension) = match clean.rsplit_once('.') {
        Some((stem, extension)) if !stem.trim().is_empty() && extension.chars().count() <= 16 => {
            (stem, Some(extension))
        }
        _ => (clean, None),
    };
    let mut stem: String = stem.chars().take(MAX_NAME).collect();
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    // 保留名称以第一个点之前的部分判断，例如 `con.tar.gz`。
    let device = stem.split('.').next().unwrap_or_default().trim_end();
    if stem.is_empty() || is_device(device) {
        stem.insert(0, '_');
    }
    match extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem,
    }
}

/// 方向控制符能让 `exe` 看起来像其他扩展名。
fn is_invisible(character: char) -> bool {
    matches!(character, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

fn is_device(stem: &str) -> bool {
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest: &str| rest.chars().count() == 1 && rest.chars().all(is_port))
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
}

fn is_port(character: char) -> bool {
    character.is_ascii_digit() || matches!(character, '¹' | '²' | '³')
}

/// 整段文本就是一个 `http` 或 `https` 网址。
pub fn as_url(text: &str) -> Option<&str> {
    let url = text.trim();
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        let head = url.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme)
            .then(|| &url[scheme.len()..])
    })?;
    let valid = !rest.is_empty()
        && !rest.starts_with(['/', '?', '#'])
        && url.len() <= 2048
        && !url
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    valid.then_some(url)
}

fn url_title(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let mut parts = rest.split('/').filter(|part| !part.is_empty());
    // 不把网址中的用户名与密码写进文件名。
    let host = parts.next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let title = match parts.next_back() {
        Some(last) => {
            let last = percent_encoding::percent_decode_str(last).decode_utf8_lossy();
            format!("{host} {last}")
        }
        None => host.to_owned(),
    };
    file_name(&title.replace('.', " "))
        .chars()
        .take(MAX_NAME)
        .collect()
}

fn text_title(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty());
    let line = line.unwrap_or_default().trim();
    let line = line.trim_start_matches(['#', '>', '-', '*', '`', ' ']);
    let title: String = line.chars().take(MAX_TITLE).collect();
    match title.trim() {
        "" => "摘录".into(),
        title => file_name(&title.replace('.', " ")),
    }
}

pub(crate) fn note(text: &str, origin: Option<&str>) -> String {
    match origin.and_then(as_url) {
        Some(origin) => format!("{}\n\n来源：<{origin}>\n", text.trim_end()),
        None => text.to_owned(),
    }
}

/// 解析剪贴板的 “HTML Format”，返回选中的片段与来源网址。
pub fn clipboard_html(bytes: &[u8]) -> Option<(String, Option<String>)> {
    let header = &bytes[..bytes.len().min(4096)];
    let header = String::from_utf8_lossy(header);
    let field = |name: &str| {
        let line = header
            .lines()
            .take(20)
            .find_map(|line| line.strip_prefix(name))?;
        Some(line.trim().to_owned())
    };
    let start: usize = field("StartFragment:")?.parse().ok()?;
    let end: usize = field("EndFragment:")?.parse().ok()?;
    let fragment = bytes.get(start..end)?;
    let origin = field("SourceURL:").filter(|url| as_url(url).is_some());
    Some((String::from_utf8_lossy(fragment).into_owned(), origin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_outside_become_safe_file_names() {
        for (name, expected) in [
            ("笔记.md", "笔记.md"),
            ("../../a:b.txt", "_.._a_b.txt"),
            ("con", "_con"),
            ("CON.tar.gz", "_CON.tar.gz"),
            ("com¹.txt", "_com¹.txt"),
            ("名称. . ", "名称"),
            ("a\u{202E}gpj.exe", "a gpj.exe"),
            ("", "_"),
            (".gitignore", "gitignore"),
        ] {
            assert_eq!(file_name(name), expected, "{name}");
        }
        assert_eq!(file_name(&"长".repeat(300)).chars().count(), MAX_NAME);
    }

    #[test]
    fn only_a_lone_web_address_is_a_url() {
        assert!(as_url(" https://例子.cn/a?b=c \n").is_some());
        for text in [
            "https://",
            "见 https://a.cn",
            "file:///c:/a",
            "https:///a",
            "https://a b",
        ] {
            assert_eq!(as_url(text), None, "{text}");
        }
        assert_eq!(
            url_title("https://me:pw@a.cn/x/%E6%96%87.html?t=1"),
            "a cn 文 html"
        );
    }

    #[test]
    fn text_keeps_its_content_and_origin() {
        let payload = Payload::Text {
            text: "## 标题\n\n正文".into(),
            html: None,
            origin: Some("https://a.cn/".into()),
        };
        let intake = inspect(payload, Path::new("C:/inbox")).unwrap();
        assert_eq!(intake.items[0].name, "标题.md");
        let source = "## 标题\n\n正文\n\n来源：<https://a.cn/>\n";
        assert_eq!(intake.items[0].source, Source::Bytes(source.into()));
        let page = Some(("<b>重</b>点".into(), Some("https://a.cn/".into())));
        let intake = inspect(Payload::text("重点".into(), page), Path::new("C:/inbox")).unwrap();
        let source = "**重**点\n\n来源：<https://a.cn/>\n";
        assert_eq!(intake.items[0].source, Source::Bytes(source.into()));
        let code = Payload::text("  a".into(), Some(("<div>a</div>".into(), None)));
        let intake = inspect(code, Path::new("C:/inbox")).unwrap();
        assert_eq!(intake.items[0].source, Source::Bytes("  a".into()));
        assert!(inspect(Payload::text(" \n".into(), None), Path::new("C:/")).is_err());
    }

    #[test]
    fn reads_the_fragment_of_clipboard_html() {
        let body = "<b>榫</b>";
        let header = |start: usize| {
            format!(
                "Version:0.9\r\nStartHTML:-1\r\nStartFragment:{start:08}\r\n\
                 EndFragment:{:08}\r\nSourceURL:https://a.cn/\r\n",
                start + body.len()
            )
        };
        let start = header(0).len();
        let source = format!("{}{body}<!--EndFragment-->", header(start));
        let (fragment, origin) = clipboard_html(source.as_bytes()).unwrap();
        assert_eq!(fragment, body);
        assert_eq!(origin.as_deref(), Some("https://a.cn/"));
        assert_eq!(
            clipboard_html(b"StartFragment:5\r\nEndFragment:99999\r\n"),
            None
        );
    }

    #[test]
    fn folders_are_listed_without_links_or_the_inbox() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for folder in ["资料/子", "收件箱"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["资料/a.md", "资料/子/b.png", "资料/.hidden", "收件箱/c.md"] {
            fs::write(root.join(file), "").unwrap();
        }
        let inbox = root.join("收件箱");
        let found = scan_folder(&root.join("资料"), &inbox, Vec::new()).unwrap();
        assert_eq!(
            found.files,
            [PathBuf::from("a.md"), Path::new("子").join("b.png")]
        );
        assert!(scan_folder(root, &inbox, Vec::new()).is_err());

        let paths = vec![
            root.join("资料"),
            root.join("资料/a.md"),
            inbox.join("c.md"),
        ];
        let intake = inspect(Payload::Files(paths), &inbox).unwrap();
        assert_eq!((intake.items.len(), intake.folders.len()), (1, 1));
        assert!(intake.skipped[0].contains("已经在收件箱中"));
    }
}
