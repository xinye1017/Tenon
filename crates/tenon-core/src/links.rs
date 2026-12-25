use std::{
    cell::OnceCell,
    collections::HashMap,
    fs::File,
    io::{BufReader, Read as _},
    path::{Component, Path, PathBuf},
};

use percent_encoding::percent_decode_str;

use crate::workspace::{EntryKind, Workspace, is_markdown};

/// 由双链改写而来的内部链接前缀，不会出现在用户的文件中。
pub const WIKI_SCHEME: &str = "tenon-wiki:";

const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_PIXELS: usize = 64_000_000;
/// 双链查找最多检查的条目数，避免在超大工作区中无限遍历。
const MAX_WIKI_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// 需要用户确认后交给系统浏览器或邮件程序。
    External(String),
    Document {
        path: PathBuf,
        fragment: Option<String>,
    },
    /// 当前文档内的标题。
    Heading(String),
    File(PathBuf),
    Ambiguous {
        paths: Vec<PathBuf>,
        fragment: Option<String>,
    },
    Missing(String),
    Blocked(String),
}

/// 链接解析所需的文件信息。移动计划用它模拟移动后的工作区。
pub(crate) trait Files {
    fn is_file(&self, path: &Path) -> bool;
    /// 名称（小写）相同的全部文件；省略扩展名时只匹配 Markdown。
    fn named(&self, name: &str) -> Vec<PathBuf>;
}

/// 解析 `document` 中的链接。双链需要遍历工作区，应在后台线程调用。
pub fn resolve_link(workspace: &Workspace, document: &Path, url: &str) -> LinkTarget {
    resolve_link_in(workspace, workspace, document, url)
}

pub(crate) fn resolve_link_in(
    files: &impl Files,
    workspace: &Workspace,
    document: &Path,
    url: &str,
) -> LinkTarget {
    if let Some(target) = url.strip_prefix(WIKI_SCHEME) {
        return resolve_wiki(files, document, &decode(target));
    }
    if let Some(scheme) = scheme(url) {
        return if ["http", "https", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        {
            LinkTarget::External(url.to_owned())
        } else {
            LinkTarget::Blocked(url.to_owned())
        };
    }
    let (path, fragment) = split_fragment(url);
    if path.is_empty() {
        return LinkTarget::Heading(fragment.unwrap_or_default());
    }
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    match resolve_path(workspace, document, &decode(path)) {
        Some(path) => existing(files, path, fragment, url),
        None => LinkTarget::Blocked(url.to_owned()),
    }
}

/// 返回可以安全加载的本地图片；否则返回展示给用户的原因。
pub fn resolve_image(
    workspace: &Workspace,
    document: &Path,
    url: &str,
) -> Result<PathBuf, &'static str> {
    resolve_image_in(workspace, workspace, document, url)
}

pub(crate) fn resolve_image_in(
    files: &impl Files,
    workspace: &Workspace,
    document: &Path,
    url: &str,
) -> Result<PathBuf, &'static str> {
    let path = if let Some(name) = url.strip_prefix(WIKI_SCHEME) {
        match resolve_wiki(files, document, &decode(name)) {
            LinkTarget::File(path) => path,
            LinkTarget::Ambiguous { .. } => return Err("有多个同名图片"),
            _ => return Err("找不到图片"),
        }
    } else if let Some(scheme) = scheme(url) {
        return Err(
            if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
                "远程图片未加载"
            } else {
                "不支持的图片地址"
            },
        );
    } else {
        resolve_path(workspace, document, &decode(url)).ok_or("图片位于工作区之外")?
    };
    check_image(&path)?;
    Ok(path)
}

pub fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// 解码前检查格式、文件大小与像素数。
pub fn check_image(path: &Path) -> Result<(), &'static str> {
    if !is_image(path) {
        return Err("不支持的图片格式");
    }
    let file = File::open(path).map_err(|_| "找不到图片")?;
    let length = file.metadata().map_err(|_| "无法读取图片")?.len();
    if length > MAX_IMAGE_BYTES {
        return Err("图片过大");
    }
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
    {
        return Ok(());
    }
    // 只读取文件头，在解码前拒绝像素数过大的图片。
    let mut header = Vec::new();
    BufReader::new(file)
        .take(512 * 1024)
        .read_to_end(&mut header)
        .map_err(|_| "无法读取图片")?;
    let size = imagesize::blob_size(&header).map_err(|_| "图片已损坏")?;
    if size.width.saturating_mul(size.height) > MAX_IMAGE_PIXELS {
        return Err("图片过大");
    }
    Ok(())
}

fn scheme(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let mut bytes = scheme.bytes();
    (bytes.next()?.is_ascii_alphabetic()
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte)))
    .then_some(scheme)
}

pub fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

fn split_fragment(url: &str) -> (&str, Option<String>) {
    match url.split_once('#') {
        Some((path, fragment)) => (path, Some(decode(fragment))),
        None => (url, None),
    }
}

/// 以 `/` 开头的路径相对工作区根目录，其余相对当前文档；越界时返回 `None`。
fn resolve_path(workspace: &Workspace, document: &Path, path: &str) -> Option<PathBuf> {
    let (mut resolved, relative) = match path.strip_prefix(['/', '\\']) {
        Some(relative) => (workspace.root().to_owned(), relative),
        None => (document.parent()?.to_owned(), path),
    };
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(name) => {
                // `a.md:stream` 会访问 NTFS 备用数据流。
                if name.to_string_lossy().contains(':') {
                    return None;
                }
                resolved.push(name);
            }
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    workspace.ensure_inside(&resolved).ok()?;
    Some(resolved)
}

fn existing(files: &impl Files, path: PathBuf, fragment: Option<String>, url: &str) -> LinkTarget {
    if files.is_file(&path) {
        if is_markdown(&path) {
            LinkTarget::Document { path, fragment }
        } else {
            LinkTarget::File(path)
        }
    } else {
        LinkTarget::Missing(decode(url))
    }
}

fn resolve_wiki(files: &impl Files, document: &Path, target: &str) -> LinkTarget {
    let (name, fragment) = match target.split_once('#') {
        Some((name, fragment)) => (name.trim(), Some(fragment.trim().to_owned())),
        None => (target.trim(), None),
    };
    if name.is_empty() {
        return LinkTarget::Heading(fragment.unwrap_or_default());
    }
    let mut paths = find_wiki(files, name);
    // 与当前文档同目录的结果没有歧义。
    if paths.len() > 1
        && let Some(sibling) = paths
            .iter()
            .position(|path| path.parent() == document.parent())
    {
        paths = vec![paths.swap_remove(sibling)];
    }
    match paths.len() {
        0 => LinkTarget::Missing(name.to_owned()),
        1 => existing(files, paths.remove(0), fragment, name),
        _ => LinkTarget::Ambiguous { paths, fragment },
    }
}

/// 按文件名或路径后缀匹配。
fn find_wiki(files: &impl Files, name: &str) -> Vec<PathBuf> {
    let wanted: Vec<String> = name
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect();
    let Some((file, parents)) = wanted.split_last() else {
        return Vec::new();
    };
    let mut found = files.named(file);
    found.retain(|path| has_parents(path, parents));
    found.sort();
    found
}

impl Files for Workspace {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn named(&self, name: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        self.visit_files(|path| {
            if names(&path).any(|known| known == name) {
                found.push(path);
            }
        });
        found
    }
}

/// 第一次按名称查找时遍历工作区，此后重复使用。只用于打开一篇文档的期间。
pub(crate) struct Listing<'a> {
    workspace: &'a Workspace,
    names: OnceCell<HashMap<String, Vec<PathBuf>>>,
}

impl<'a> Listing<'a> {
    pub fn new(workspace: &'a Workspace) -> Self {
        Self {
            workspace,
            names: OnceCell::new(),
        }
    }
}

impl Files for Listing<'_> {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn named(&self, name: &str) -> Vec<PathBuf> {
        let names = self.names.get_or_init(|| {
            let mut found: HashMap<String, Vec<PathBuf>> = HashMap::new();
            self.workspace.visit_files(|path| {
                for name in names(&path) {
                    found.entry(name).or_default().push(path.clone());
                }
            });
            found
        });
        names.get(name).cloned().unwrap_or_default()
    }
}

impl Workspace {
    fn visit_files(&self, mut visit: impl FnMut(PathBuf)) {
        let mut pending = vec![self.root().to_owned()];
        let mut visited = 0;
        while let Some(directory) = pending.pop() {
            for entry in self.list(&directory).unwrap_or_default() {
                visited += 1;
                if visited > MAX_WIKI_ENTRIES {
                    return;
                }
                match entry.kind {
                    EntryKind::Directory => pending.push(entry.path),
                    EntryKind::Link => {}
                    EntryKind::Markdown | EntryKind::File => visit(entry.path),
                }
            }
        }
    }
}

/// 双链可以使用的名称（小写）：文件名，以及 Markdown 去掉扩展名的名称。
pub(crate) fn names(path: &Path) -> impl Iterator<Item = String> + use<> {
    let stem = is_markdown(path).then(|| path.file_stem()).flatten();
    [path.file_name(), stem]
        .into_iter()
        .flatten()
        .map(|name| name.to_string_lossy().to_lowercase())
        .collect::<Vec<_>>()
        .into_iter()
}

fn has_parents(path: &Path, parents: &[String]) -> bool {
    let mut actual = path
        .parent()
        .into_iter()
        .flat_map(|parent| parent.components().rev());
    parents.iter().rev().all(|expected| {
        actual.next().is_some_and(|component| {
            component.as_os_str().to_string_lossy().to_lowercase() == *expected
        })
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn vault() -> (tempfile::TempDir, Workspace, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        for folder in ["a", "b", "图 片"] {
            fs::create_dir(directory.path().join(folder)).unwrap();
        }
        for file in [
            "index.md",
            "a/同名.md",
            "b/同名.md",
            "a/唯一 笔记.md",
            "a/x.txt",
        ] {
            fs::write(directory.path().join(file), "# 标题").unwrap();
        }
        let workspace = Workspace::open(directory.path(), Vec::new()).unwrap();
        let document = workspace.root().join("index.md");
        (directory, workspace, document)
    }

    #[test]
    fn resolves_relative_links_with_encoding_and_fragments() {
        let (_guard, workspace, document) = vault();
        let resolve = |url: &str| resolve_link(&workspace, &document, url);
        assert_eq!(
            resolve("a/%E5%94%AF%E4%B8%80%20笔记.md#标题"),
            LinkTarget::Document {
                path: workspace.root().join("a").join("唯一 笔记.md"),
                fragment: Some("标题".into()),
            }
        );
        assert_eq!(resolve("#标题"), LinkTarget::Heading("标题".into()));
        assert_eq!(resolve("none.md"), LinkTarget::Missing("none.md".into()));
        assert!(matches!(resolve("/a/x.txt"), LinkTarget::File(_)));
    }

    #[test]
    fn blocks_paths_outside_the_workspace_and_unknown_schemes() {
        let (_guard, workspace, document) = vault();
        for url in [
            "../secret.md",
            "a/../../secret.md",
            "C:\\Windows\\win.ini",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "ms-settings:about",
            "//server/share/../../../x",
            "a%2F..%2F..%2Fsecret.md",
            "./index.md:stream",
        ] {
            assert!(
                matches!(
                    resolve_link(&workspace, &document, url),
                    LinkTarget::Blocked(_)
                ),
                "{url}"
            );
        }
        assert!(matches!(
            resolve_link(&workspace, &document, "HTTPS://example.com"),
            LinkTarget::External(_)
        ));
    }

    #[test]
    fn wiki_links_report_ambiguity_instead_of_guessing() {
        let (_guard, workspace, document) = vault();
        let resolve = |document: &Path, name: &str| {
            resolve_link(&workspace, document, &format!("{WIKI_SCHEME}{name}"))
        };
        assert!(matches!(
            resolve(&document, "唯一 笔记#标题"),
            LinkTarget::Document {
                fragment: Some(_),
                ..
            }
        ));
        assert!(matches!(
            resolve(&document, "同名"),
            LinkTarget::Ambiguous { paths, .. } if paths.len() == 2
        ));
        assert!(matches!(
            resolve(&document, "b/同名"),
            LinkTarget::Document { .. }
        ));
        let sibling = workspace.root().join("a").join("唯一 笔记.md");
        assert!(matches!(
            resolve(&sibling, "同名"),
            LinkTarget::Document { .. }
        ));
        assert_eq!(resolve(&document, "x"), LinkTarget::Missing("x".into()));
    }

    #[test]
    fn checks_images_before_loading() {
        let (_guard, workspace, document) = vault();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(8u32.to_be_bytes());
        png.extend(8u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        fs::write(workspace.root().join("图 片/ok.png"), &png).unwrap();
        png[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        fs::write(workspace.root().join("图 片/bomb.png"), &png).unwrap();
        fs::write(workspace.root().join("图 片/bad.png"), "x").unwrap();
        let resolve = |url: &str| resolve_image(&workspace, &document, url);
        assert!(resolve("图%20片/ok.png").is_ok());
        assert!(resolve("tenon-wiki:ok.png").is_ok());
        assert_eq!(resolve("图 片/bomb.png"), Err("图片过大"));
        assert_eq!(resolve("图 片/bad.png"), Err("图片已损坏"));
        assert_eq!(resolve("https://example.com/a.png"), Err("远程图片未加载"));
        assert_eq!(resolve("../a.png"), Err("图片位于工作区之外"));
        assert_eq!(resolve("a/x.txt"), Err("不支持的图片格式"));
    }

    #[test]
    fn a_listing_finds_the_same_files_as_the_workspace() {
        let (_directory, workspace, _) = vault();
        let listing = Listing::new(&workspace);
        for name in ["同名", "同名.md", "x.txt", "唯一 笔记", "没有"] {
            let (mut listed, mut walked) = (listing.named(name), workspace.named(name));
            listed.sort();
            walked.sort();
            assert_eq!(listed, walked);
        }
    }
}
