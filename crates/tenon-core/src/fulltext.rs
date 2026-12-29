//! 纯 Rust CJK bigram + Unicode 词元增量全文倒排索引（ADR 0012）。
//!
//! 仅作为可随时丢弃重建的本地缓存存放在 `<data_dir>/search/<hash>.json`，
//! 永远不修改工作区内的任何 Markdown 文件，也不引入 SQLite / C 构建依赖。

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    document::read_document,
    workspace::{EntryKind, Workspace},
};

const INDEX_VERSION: u32 = 1;
const MAX_INDEX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_BODY_CHARS: usize = 32_000;
const SNIPPET_BEFORE_CHARS: usize = 42;
const SNIPPET_AFTER_CHARS: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    root: PathBuf,
    docs: BTreeMap<String, IndexedDoc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IndexedDoc {
    relative: String,
    name: String,
    title: String,
    headings: Vec<String>,
    tags: Vec<String>,
    modified_secs: u64,
    modified_nanos: u32,
    size: u64,
    body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub relative: String,
    pub name: String,
    pub title: String,
    pub snippet: String,
    pub score: u32,
    pub modified_secs: u64,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStats {
    pub indexed: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

pub struct FulltextIndex {
    cache_path: PathBuf,
    workspace_root: PathBuf,
    docs: BTreeMap<String, IndexedDoc>,
    doc_keys: Vec<String>,
    postings: HashMap<String, Vec<u32>>,
}

impl FulltextIndex {
    pub fn cache_path(data_dir: &Path, workspace_root: &Path) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(workspace_root.to_string_lossy().as_bytes());
        let digest = hasher.finalize();
        let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        data_dir.join("search").join(format!("{hex}.json"))
    }

    pub fn open(data_dir: &Path, workspace: &Workspace) -> Self {
        let root = workspace.root().to_owned();
        let cache_path = Self::cache_path(data_dir, &root);
        let docs = fs::read_to_string(&cache_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<CacheFile>(&raw).ok())
            .filter(|cache| cache.version == INDEX_VERSION && cache.root == root)
            .map(|cache| cache.docs)
            .unwrap_or_default();
        let mut index = Self {
            cache_path,
            workspace_root: root,
            docs,
            doc_keys: Vec::new(),
            postings: HashMap::new(),
        };
        index.rebuild_postings();
        index
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// 增量扫描工作区中的 Markdown 文件，仅重解析新增或变更的文档。
    pub fn sync(&mut self, workspace: &Workspace) -> IndexStats {
        let mut stats = IndexStats::default();
        let mut seen = HashSet::new();
        let mut directories = vec![workspace.root().to_owned()];

        while let Some(dir) = directories.pop() {
            let Ok(entries) = workspace.list(&dir) else {
                continue;
            };
            for entry in entries {
                match entry.kind {
                    EntryKind::Directory => directories.push(entry.path),
                    EntryKind::Markdown => {
                        let Ok(meta) = fs::metadata(&entry.path) else {
                            continue;
                        };
                        if meta.len() > MAX_INDEX_FILE_BYTES {
                            continue;
                        }
                        let relative = entry
                            .path
                            .strip_prefix(workspace.root())
                            .unwrap_or(&entry.path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        seen.insert(relative.clone());

                        let (modified_secs, modified_nanos) = meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
                        let size = meta.len();

                        if let Some(existing) = self.docs.get(&relative)
                            && existing.modified_secs == modified_secs
                            && existing.modified_nanos == modified_nanos
                            && existing.size == size
                        {
                            continue;
                        }

                        let Ok(source) = read_document(&entry.path) else {
                            continue;
                        };
                        let name = entry.name.clone();
                        let stem = entry
                            .path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| name.clone());
                        let (title, headings, tags, body) = extract_markdown_fields(&source, &stem);
                        let is_new = !self.docs.contains_key(&relative);
                        self.docs.insert(
                            relative.clone(),
                            IndexedDoc {
                                relative,
                                name,
                                title,
                                headings,
                                tags,
                                modified_secs,
                                modified_nanos,
                                size,
                                body,
                            },
                        );
                        if is_new {
                            stats.added += 1;
                        } else {
                            stats.updated += 1;
                        }
                    }
                    EntryKind::File | EntryKind::Link => {}
                }
            }
        }

        let before = self.docs.len();
        self.docs.retain(|rel, _| seen.contains(rel));
        stats.removed = before.saturating_sub(self.docs.len());
        stats.indexed = self.docs.len();

        if stats.added > 0
            || stats.updated > 0
            || stats.removed > 0
            || self.doc_keys.len() != self.docs.len()
        {
            self.rebuild_postings();
        }
        stats
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(parent) = self.cache_path.parent() else {
            return Err("无法确定搜索缓存目录".into());
        };
        fs::create_dir_all(parent).map_err(|e| format!("无法创建搜索缓存目录：{e}"))?;
        let payload = CacheFile {
            version: INDEX_VERSION,
            root: self.workspace_root.clone(),
            docs: self.docs.clone(),
        };
        let bytes = serde_json::to_vec(&payload).map_err(|e| format!("序列化搜索索引失败：{e}"))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| format!("创建临时缓存文件失败：{e}"))?;
        temp.write_all(&bytes)
            .map_err(|e| format!("写入搜索缓存失败：{e}"))?;
        temp.flush().map_err(|e| format!("刷新搜索缓存失败：{e}"))?;
        temp.persist(&self.cache_path)
            .map_err(|e| format!("保存搜索缓存失败：{}", e.error))?;
        Ok(())
    }

    fn rebuild_postings(&mut self) {
        self.doc_keys.clear();
        self.postings.clear();
        let mut word = String::with_capacity(64);
        let mut cjk = Vec::with_capacity(64);
        let mut bigram = String::with_capacity(8);

        for (idx, (key, doc)) in self.docs.iter().enumerate() {
            let doc_id = idx as u32;
            self.doc_keys.push(key.clone());

            let mut add = |token: &str| {
                if let Some(list) = self.postings.get_mut(token) {
                    if list.last().copied() != Some(doc_id) {
                        list.push(doc_id);
                    }
                } else {
                    self.postings.insert(token.to_owned(), vec![doc_id]);
                }
            };

            for field in [
                doc.title.as_str(),
                doc.name.as_str(),
                doc.relative.as_str(),
                doc.body.as_str(),
            ] {
                for_each_token(field, &mut word, &mut cjk, &mut bigram, &mut add);
            }
            for h in &doc.headings {
                for_each_token(h, &mut word, &mut cjk, &mut bigram, &mut add);
            }
            for t in &doc.tags {
                for_each_token(t, &mut word, &mut cjk, &mut bigram, &mut add);
            }
        }
    }

    pub fn recent(&self, limit: usize) -> Vec<SearchHit> {
        let mut list: Vec<&IndexedDoc> = self.docs.values().collect();
        list.sort_by(|a, b| {
            b.modified_secs
                .cmp(&a.modified_secs)
                .then_with(|| b.modified_nanos.cmp(&a.modified_nanos))
                .then_with(|| a.relative.cmp(&b.relative))
        });
        list.into_iter()
            .take(limit)
            .map(|doc| SearchHit {
                path: self
                    .workspace_root
                    .join(&doc.relative)
                    .to_string_lossy()
                    .into_owned(),
                relative: doc.relative.clone(),
                name: doc.name.clone(),
                title: doc.title.clone(),
                snippet: make_snippet(&doc.body, None),
                score: 0,
                modified_secs: doc.modified_secs,
                tags: doc.tags.clone(),
            })
            .collect()
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.recent(limit);
        }
        let clauses: Vec<String> = trimmed
            .split_whitespace()
            .map(|s| s.to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if clauses.is_empty() {
            return self.recent(limit);
        }

        let candidates = self.candidate_docs(&clauses);
        let mut hits = Vec::new();
        for doc_idx in candidates {
            let Some(key) = self.doc_keys.get(doc_idx) else {
                continue;
            };
            let Some(doc) = self.docs.get(key) else {
                continue;
            };
            let Some(score) = score_doc(doc, &clauses) else {
                continue;
            };
            hits.push(SearchHit {
                path: self
                    .workspace_root
                    .join(&doc.relative)
                    .to_string_lossy()
                    .into_owned(),
                relative: doc.relative.clone(),
                name: doc.name.clone(),
                title: doc.title.clone(),
                snippet: make_snippet(&doc.body, clauses.first().map(String::as_str)),
                score,
                modified_secs: doc.modified_secs,
                tags: doc.tags.clone(),
            });
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.modified_secs.cmp(&a.modified_secs))
                .then_with(|| a.relative.cmp(&b.relative))
        });
        hits.truncate(limit);
        hits
    }

    fn candidate_docs(&self, clauses: &[String]) -> Vec<usize> {
        let mut current: Option<HashSet<u32>> = None;
        for clause in clauses {
            let tokens = tokenize(clause);
            if tokens.is_empty() {
                continue;
            }
            for token in tokens {
                let mut matched = HashSet::new();
                if let Some(list) = self.postings.get(&token) {
                    matched.extend(list.iter().copied());
                }
                // 对长度 >= 2 的非 CJK 词元支持前缀匹配（例如 algo -> algorithms）。
                let is_word = token.chars().all(|c| !is_cjk(c));
                if is_word && token.chars().count() >= 2 {
                    for (key, list) in &self.postings {
                        if key != &token && key.starts_with(&token) {
                            matched.extend(list.iter().copied());
                        }
                    }
                }
                if matched.is_empty() {
                    // 单字 CJK 或标点混合词：回退到全量候选，交由 score_doc 做精确子串过滤。
                    if token.chars().count() == 1 && token.chars().all(is_cjk) {
                        continue;
                    }
                    return Vec::new();
                }
                current = Some(match current {
                    None => matched,
                    Some(prev) => prev.intersection(&matched).copied().collect(),
                });
                if current.as_ref().is_some_and(HashSet::is_empty) {
                    return Vec::new();
                }
            }
        }
        match current {
            Some(set) => set.into_iter().map(|i| i as usize).collect(),
            None => (0..self.doc_keys.len()).collect(),
        }
    }

    /// 生成可直接附带给 AI 助手的简洁相关笔记片段。
    pub fn format_ai_context(&self, query: &str, limit: usize) -> (Vec<SearchHit>, String) {
        let normalized = query.trim().to_ascii_lowercase();
        let hits = if normalized.is_empty()
            || normalized == "recent"
            || query.trim() == "最近"
            || query.trim() == "最近收藏"
        {
            self.recent(limit)
        } else {
            self.search(query, limit)
        };
        if hits.is_empty() {
            return (hits, String::new());
        }
        let mut out = String::new();
        out.push_str(&format!("库内检索结果（共 {} 篇匹配）：\n", hits.len()));
        for (i, hit) in hits.iter().enumerate() {
            out.push_str(&format!(
                "{}. {} (`{}`)\n   摘要：{}\n",
                i + 1,
                hit.title,
                hit.relative,
                hit.snippet.replace('\n', " ")
            ));
        }
        (hits, out)
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF // Hiragana & Katakana
            | 0x3400..=0x4DBF // CJK Unified Ideographs Ext A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0x20000..=0x2A6DF // CJK Ext B
    )
}

fn for_each_token(
    text: &str,
    word: &mut String,
    cjk: &mut Vec<char>,
    bigram: &mut String,
    emit: &mut impl FnMut(&str),
) {
    word.clear();
    cjk.clear();

    let flush_word = |word: &mut String, emit: &mut dyn FnMut(&str)| {
        if !word.is_empty() {
            emit(word.as_str());
            word.clear();
        }
    };
    let flush_cjk = |cjk: &mut Vec<char>, bigram: &mut String, emit: &mut dyn FnMut(&str)| {
        if cjk.len() == 1 {
            bigram.clear();
            bigram.push(cjk[0]);
            emit(bigram.as_str());
        } else if cjk.len() >= 2 {
            for pair in cjk.windows(2) {
                bigram.clear();
                bigram.push(pair[0]);
                bigram.push(pair[1]);
                emit(bigram.as_str());
            }
        }
        cjk.clear();
    };

    for ch in text.chars() {
        if is_cjk(ch) {
            flush_word(word, emit);
            cjk.push(ch);
        } else if ch.is_alphanumeric() {
            flush_cjk(cjk, bigram, emit);
            for lc in ch.to_lowercase() {
                word.push(lc);
            }
        } else {
            flush_word(word, emit);
            flush_cjk(cjk, bigram, emit);
        }
    }
    flush_word(word, emit);
    flush_cjk(cjk, bigram, emit);
}

fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut cjk = Vec::new();
    let mut bigram = String::with_capacity(8);
    for_each_token(text, &mut word, &mut cjk, &mut bigram, &mut |tok| {
        tokens.push(tok.to_owned());
    });
    tokens
}

fn extract_markdown_fields(source: &str, stem: &str) -> (String, Vec<String>, Vec<String>, String) {
    let mut title: Option<String> = None;
    let mut headings = Vec::new();
    let mut tags = Vec::new();
    let mut tag_seen = HashSet::new();
    let mut body = String::new();
    let mut in_fence = false;
    let mut body_chars = 0usize;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        let line = if in_fence {
            trimmed
        } else if let Some(rest) = strip_heading(trimmed) {
            if title.is_none() {
                title = Some(rest.to_owned());
            }
            if headings.len() < 120 {
                headings.push(rest.to_owned());
            }
            rest
        } else {
            collect_inline_tags(trimmed, &mut tags, &mut tag_seen);
            trimmed
                .trim_start_matches(['>', '-', '*', '+'])
                .trim_start()
        };

        if !line.is_empty() && body_chars < MAX_BODY_CHARS {
            if !body.is_empty() {
                body.push(' ');
                body_chars += 1;
            }
            for ch in line.chars() {
                if body_chars >= MAX_BODY_CHARS {
                    break;
                }
                body.push(ch);
                body_chars += 1;
            }
        }
    }

    (
        title.unwrap_or_else(|| stem.to_owned()),
        headings,
        tags,
        body,
    )
}

fn strip_heading(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let text = rest.trim().trim_end_matches('#').trim();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

fn collect_inline_tags(line: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            let start = i + 1;
            let mut end = start;
            while end < chars.len()
                && (chars[end].is_alphanumeric()
                    || is_cjk(chars[end])
                    || chars[end] == '_'
                    || chars[end] == '-')
                && end - start < 40
            {
                end += 1;
            }
            if end > start {
                let tag: String = chars[start..end].iter().collect();
                let all_digits = tag.chars().all(|c| c.is_ascii_digit());
                if !all_digits && seen.insert(tag.to_lowercase()) && out.len() < 40 {
                    out.push(tag);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

fn score_doc(doc: &IndexedDoc, clauses: &[String]) -> Option<u32> {
    let title_l = doc.title.to_lowercase();
    let name_l = doc.name.to_lowercase();
    let rel_l = doc.relative.to_lowercase();
    let headings_l: Vec<String> = doc.headings.iter().map(|h| h.to_lowercase()).collect();
    let tags_l: Vec<String> = doc.tags.iter().map(|t| t.to_lowercase()).collect();
    let body_l = doc.body.to_lowercase();

    let mut total = 0u32;
    for clause in clauses {
        let mut s = 0u32;
        if title_l.contains(clause.as_str()) {
            s += 12;
        }
        if name_l.contains(clause.as_str()) {
            s += 10;
        }
        if tags_l.iter().any(|t| t.contains(clause.as_str())) {
            s += 8;
        }
        if headings_l.iter().any(|h| h.contains(clause.as_str())) {
            s += 6;
        }
        if rel_l.contains(clause.as_str()) {
            s += 4;
        }
        let body_hits = body_l.matches(clause.as_str()).count().min(5) as u32;
        s += body_hits;
        if s == 0 {
            return None;
        }
        total += s;
    }
    Some(total)
}

fn make_snippet(body: &str, needle: Option<&str>) -> String {
    let cleaned = body.trim();
    if cleaned.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = cleaned.chars().collect();
    let match_char_idx = needle
        .filter(|n| !n.is_empty())
        .and_then(|n| {
            let lower_needle = n.to_lowercase();
            let lower_body = cleaned.to_lowercase();
            lower_body
                .find(&lower_needle)
                .map(|byte_idx| lower_body[..byte_idx].chars().count())
        })
        .unwrap_or(0);

    let start = match_char_idx.saturating_sub(SNIPPET_BEFORE_CHARS);
    let end = (match_char_idx + SNIPPET_AFTER_CHARS).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    for ch in &chars[start..end] {
        out.push(*ch);
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_two_char_cjk_and_english_queries_with_snippets() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let vault = tmp.path().join("vault");
        fs::create_dir_all(vault.join("algo")).unwrap();
        fs::create_dir_all(vault.join("net")).unwrap();

        let note1 = vault.join("algo/window.md");
        let note2 = vault.join("net/tcp.md");
        fs::write(
            &note1,
            "# 滑动窗口模板\n\n标签：#算法 #双指针\n\n用滑窗维护最长无重复子串，时间复杂度 O(n)。\n",
        )
        .unwrap();
        fs::write(
            &note2,
            "# TCP 接收窗口\n\n网络拥塞控制与流量控制中的滑动窗口协议说明。Algorithms reference.\n",
        )
        .unwrap();

        let ws = Workspace::open(&vault, Vec::new()).unwrap();
        let mut idx = FulltextIndex::open(&data, &ws);
        let stats = idx.sync(&ws);
        assert_eq!(stats.indexed, 2);
        assert_eq!(stats.added, 2);
        idx.save().unwrap();

        // 二字中文检索（SQLite unicode61 无法命中的典型场景）
        let hits = idx.search("滑窗", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "滑动窗口模板");
        assert!(hits[0].snippet.contains("滑窗"));

        let hits_net = idx.search("网络", 10);
        assert_eq!(hits_net.len(), 1);
        assert_eq!(hits_net[0].relative, "net/tcp.md");

        // 英文前缀检索
        let hits_en = idx.search("algo", 10);
        assert_eq!(hits_en.len(), 2);

        // 重开缓存验证
        let reopened = FulltextIndex::open(&data, &ws);
        assert_eq!(reopened.doc_count(), 2);
        assert_eq!(reopened.search("算法", 10).len(), 1);

        // 验证未修改工作区文件
        let orig = fs::read_to_string(&note1).unwrap();
        assert!(orig.starts_with("# 滑动窗口模板"));
    }

    #[test]
    fn incremental_sync_updates_and_removes_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let vault = tmp.path().join("vault");
        fs::create_dir_all(&vault).unwrap();

        let a = vault.join("a.md");
        fs::write(&a, "# 第一篇\n\n旧关键词火星").unwrap();

        let ws = Workspace::open(&vault, Vec::new()).unwrap();
        let mut idx = FulltextIndex::open(&data, &ws);
        idx.sync(&ws);
        assert_eq!(idx.search("火星", 10).len(), 1);

        // 更新并新增
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&a, "# 第一篇\n\n新关键词木星").unwrap();
        fs::write(vault.join("b.md"), "# 第二篇\n\n土星环笔记").unwrap();
        let s2 = idx.sync(&ws);
        assert_eq!(s2.added, 1);
        assert_eq!(s2.updated, 1);
        assert!(idx.search("火星", 10).is_empty());
        assert_eq!(idx.search("木星", 10).len(), 1);
        assert_eq!(idx.search("土星", 10).len(), 1);

        // 删除
        fs::remove_file(vault.join("b.md")).unwrap();
        let s3 = idx.sync(&ws);
        assert_eq!(s3.removed, 1);
        assert!(idx.search("土星", 10).is_empty());
    }

    #[test]
    fn ai_context_handles_recent_and_topic_queries() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let vault = tmp.path().join("vault");
        fs::create_dir_all(&vault).unwrap();
        fs::write(
            vault.join("note.md"),
            "# Rust 异步\n\nTokio 任务调度与取消安全。\n",
        )
        .unwrap();

        let ws = Workspace::open(&vault, Vec::new()).unwrap();
        let mut idx = FulltextIndex::open(&data, &ws);
        idx.sync(&ws);
        let (hits, ctx) = idx.format_ai_context("最近收藏", 5);
        assert_eq!(hits.len(), 1);
        assert!(ctx.contains("Rust 异步"));
    }
}
