//! 收藏任务的记录与恢复。设计见 `docs/adr/0007-capture-jobs-and-web.md`。

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    capture::{self, Item, Source},
    html,
    inbox::{self, Staged},
    settings::write_atomically,
    web::{self, Reach},
};

/// 完成与取消的记录只保留最近的部分；失败的一直保留到用户处理。
const MAX_FINISHED: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// 已登记，尚未保存。
    Accepted,
    /// 原始内容已在收件箱中。
    Staged,
    /// 正在获取网页正文。
    Extracting,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    File(PathBuf),
    /// 无法重新读取的内容，保存成功之前暂存在应用数据中。
    Stored,
    Url(String),
}

/// 改名之前记下的结果，用于在崩溃后判断是否已经保存。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    /// Unix 秒。
    pub created: u64,
    pub inbox: PathBuf,
    /// 相对收件箱的文件夹，只在导入文件夹时使用。
    pub folder: Option<PathBuf>,
    pub name: String,
    pub origin: Origin,
    pub state: State,
    pub planned: Option<Planned>,
    /// 实际保存的位置。
    pub saved: Option<PathBuf>,
    /// 网页正文，另存为一个文件。
    #[serde(default)]
    pub planned_article: Option<Planned>,
    #[serde(default)]
    pub article: Option<PathBuf>,
    pub error: Option<String>,
}

impl Job {
    fn directory(&self) -> PathBuf {
        match &self.folder {
            Some(folder) => self.inbox.join(folder),
            None => self.inbox.clone(),
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.state, State::Done | State::Failed | State::Cancelled)
    }
}

/// 应用数据中的任务目录。
#[derive(Debug)]
pub struct Store {
    directory: PathBuf,
    /// 同时运行的另一个 Tenon 持有它时，这里不恢复任务，避免重复保存。
    lock: Option<File>,
    reach: Reach,
}

impl Store {
    pub fn open(data_directory: &Path) -> Result<Self> {
        let directory = data_directory.join("capture");
        let open = || -> io::Result<Option<File>> {
            fs::create_dir_all(directory.join("jobs"))?;
            fs::create_dir_all(directory.join("content"))?;
            let file = File::create(directory.join("lock"))?;
            Ok(file.try_lock().is_ok().then_some(file))
        };
        let lock = open().map_err(|source| Error::Write {
            path: directory.clone(),
            source,
        })?;
        Ok(Self {
            directory,
            lock,
            reach: Reach::Public,
        })
    }

    fn record(&self, id: &str) -> PathBuf {
        self.directory.join("jobs").join(format!("{id}.json"))
    }

    fn content(&self, id: &str) -> PathBuf {
        self.directory.join("content").join(id)
    }

    /// 登记一个任务。返回之后，即使程序退出也会在下次启动时继续。
    pub fn accept(&self, inbox: &Path, folder: Option<PathBuf>, item: Item) -> Result<Job> {
        let id = new_id();
        let origin = match item.source {
            Source::File(path) => Origin::File(path),
            Source::Url(url) => Origin::Url(url),
            Source::Bytes(bytes) => {
                write_atomically(&self.content(&id), &bytes)?;
                Origin::Stored
            }
        };
        let job = Job {
            id,
            created: now(),
            inbox: inbox.to_owned(),
            folder,
            name: item.name,
            origin,
            state: State::Accepted,
            planned: None,
            saved: None,
            planned_article: None,
            article: None,
            error: None,
        };
        self.save(&job)?;
        Ok(job)
    }

    pub fn save(&self, job: &Job) -> Result<()> {
        let source = serde_json::to_vec_pretty(job)
            .map_err(|error| Error::Capture(format!("无法记录任务：{error}")))?;
        write_atomically(&self.record(&job.id), &source)
    }

    /// 读取以前的任务，从新到旧。未完成的任务应当重新运行。
    pub fn load(&self) -> Result<(Vec<Job>, Vec<Error>)> {
        let directory = self.directory.join("jobs");
        if self.lock.is_none() {
            return Ok(Default::default());
        }
        let read_error = |source| Error::Read {
            path: directory.clone(),
            source,
        };
        let (mut jobs, mut errors) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(&directory).map_err(read_error)? {
            let path = entry.map_err(read_error)?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            match read_job(&path) {
                Ok(job) => jobs.push(job),
                Err(error) => errors.push(error),
            }
        }
        jobs.sort_by(|a, b| b.id.cmp(&a.id));
        let mut finished = 0;
        jobs.retain(|job| {
            let droppable = matches!(job.state, State::Done | State::Cancelled);
            finished += usize::from(droppable);
            let keep = !droppable || finished <= MAX_FINISHED;
            if !keep {
                let _ = self.remove(job);
            }
            keep
        });
        Ok((jobs, errors))
    }
}

impl Store {
    /// 执行任务的下一步并记录结果。网页分为保存链接与获取正文两步。
    /// 只在记录无法写入时返回错误。
    pub fn run(&self, job: &mut Job, cancelled: &AtomicBool) -> Result<()> {
        let result = if job.saved.is_none() {
            self.stage(job, cancelled)
                .map_err(|error| error.to_string())
        } else {
            self.extract(job, cancelled)
                .map_err(|reason| format!("已保存链接，正文未抓取：{reason}"))
        };
        let extracting = matches!(job.origin, Origin::Url(_)) && job.article.is_none();
        (job.state, job.error) = match result {
            _ if cancelled.load(Ordering::Relaxed) && (job.saved.is_none() || extracting) => {
                (State::Cancelled, None)
            }
            Err(error) => (State::Failed, Some(error)),
            Ok(()) if extracting => (State::Extracting, None),
            Ok(()) => (State::Done, None),
        };
        self.save(job)
    }

    fn extract(&self, job: &mut Job, cancelled: &AtomicBool) -> std::result::Result<(), String> {
        let Origin::Url(url) = job.origin.clone() else {
            return Ok(());
        };
        let directory = job.directory();
        let text = |error: Error| error.to_string();
        inbox::check(&directory).map_err(text)?;
        inbox::discard(&directory, &job.id).map_err(text)?;
        if let Some(planned) = &job.planned_article
            && inbox::hash(&planned.path).is_ok_and(|hash| hash == planned.sha256)
        {
            job.article = Some(planned.path.clone());
            return Ok(());
        }
        let article = web::fetch(&url, self.reach, cancelled)?;
        let title = article.title.as_deref().unwrap_or("网页正文");
        let name = capture::file_name(&title.replace('.', " "));
        let mut content = capture::note(&article.markdown, Some(&url));
        if let Some(title) = &article.title
            && !content.starts_with("# ")
        {
            content = format!("# {}\n\n{content}", html::plain(title).trim_end());
        }
        let source = Source::Bytes(content.into_bytes());
        let staged = Staged::write(&directory, &job.id, &source, cancelled).map_err(text)?;
        let path = staged
            .commit(&format!("{name}.md"), |path, sha256| {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(Error::Capture("已取消".into()));
                }
                job.planned_article = Some(Planned {
                    path: path.to_owned(),
                    sha256: sha256.to_owned(),
                });
                self.save(job)
            })
            .map_err(text)?;
        job.article = Some(path);
        Ok(())
    }

    fn stage(&self, job: &mut Job, cancelled: &AtomicBool) -> Result<()> {
        let directory = job.directory();
        inbox::check(&directory)?;
        // 上次中断留下的临时文件，名称由任务决定，不会误删其他文件。
        inbox::discard(&directory, &job.id)?;
        if let Some(planned) = &job.planned
            && inbox::hash(&planned.path).is_ok_and(|hash| hash == planned.sha256)
        {
            let path = planned.path.clone();
            return self.staged(job, path);
        }
        let source = match &job.origin {
            Origin::File(path) => Source::File(path.clone()),
            Origin::Url(url) => Source::Url(url.clone()),
            Origin::Stored => Source::File(self.content(&job.id)),
        };
        let staged = Staged::write(&directory, &job.id, &source, cancelled)?;
        let name = job.name.clone();
        let path = staged.commit(&name, |path, sha256| {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Error::Capture("已取消，没有保存".into()));
            }
            job.planned = Some(Planned {
                path: path.to_owned(),
                sha256: sha256.to_owned(),
            });
            self.save(job)
        })?;
        self.staged(job, path)
    }

    fn staged(&self, job: &mut Job, path: PathBuf) -> Result<()> {
        job.saved = Some(path);
        job.state = State::Staged;
        self.save(job)?;
        if job.origin == Origin::Stored {
            let _ = fs::remove_file(self.content(&job.id));
        }
        Ok(())
    }

    /// 让失败或取消的任务重新排队。
    pub fn retry(&self, job: &mut Job) -> Result<()> {
        job.state = State::Accepted;
        job.error = None;
        self.save(job)
    }

    /// 只删除任务记录与暂存内容，不影响收件箱中的文件。
    pub fn remove(&self, job: &Job) -> Result<()> {
        for path in [self.record(&job.id), self.content(&job.id)] {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(Error::Write {
                        path,
                        source: error,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn read_job(path: &Path) -> Result<Job> {
    let invalid = |message: String| {
        Error::Capture(format!(
            "收藏任务 {} 无法读取：{message}。Tenon 没有删除它",
            path.display()
        ))
    };
    let source = fs::read(path).map_err(|error| invalid(error.to_string()))?;
    let job: Job = serde_json::from_slice(&source).map_err(|error| invalid(error.to_string()))?;
    // 编号会成为文件名的一部分。
    let valid = path.file_stem().is_some_and(|stem| stem == job.id.as_str())
        && job
            .id
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == '-');
    let inside = job.folder.as_ref().is_none_or(|folder| {
        folder
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
    });
    if !valid || !inside {
        return Err(invalid("内容与文件名不符".into()));
    }
    Ok(job)
}

/// 按时间递增，同一进程内不重复。
fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = time.map_or(0, |time| time.as_micros());
    let count = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{time:016x}-{:08x}-{count:06x}", std::process::id())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests;
