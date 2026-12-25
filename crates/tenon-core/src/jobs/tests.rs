use super::*;
use crate::web::tests::{HTML, Server, body, page, serve};

struct Setup {
    data: tempfile::TempDir,
    inbox: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let inbox = data.path().canonicalize().unwrap().join("收件箱");
        fs::create_dir(&inbox).unwrap();
        Self { data, inbox }
    }

    fn store(&self) -> Store {
        Store::open(self.data.path()).unwrap()
    }

    fn accept(&self, store: &Store, text: &str) -> Job {
        let item = Item {
            name: "笔记.md".into(),
            source: Source::Bytes(text.into()),
        };
        store.accept(&self.inbox, None, item).unwrap()
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.inbox).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn run(store: &Store, job: &mut Job) {
    store.run(job, &AtomicBool::new(false)).unwrap();
}

#[test]
fn an_accepted_job_survives_a_restart() {
    let setup = Setup::new();
    drop(setup.accept(&setup.store(), "正文"));
    let store = setup.store();
    let (mut jobs, errors) = store.load().unwrap();
    assert!(errors.is_empty());
    assert_eq!(jobs[0].state, State::Accepted);
    run(&store, &mut jobs[0]);
    assert_eq!(jobs[0].state, State::Done);
    assert_eq!(setup.files(), ["笔记.md"]);
    assert!(!store.content(&jobs[0].id).exists());
    assert_eq!(store.load().unwrap().0, jobs);
}

/// 在保存过程的每个阶段强制结束，再恢复两次，都只得到一份文件。
#[test]
fn recovery_never_saves_twice() {
    for renamed in [false, true] {
        let setup = Setup::new();
        let store = setup.store();
        let mut job = setup.accept(&store, "正文");
        let staged = Staged::write(
            &setup.inbox,
            &job.id,
            &Source::File(store.content(&job.id)),
            &AtomicBool::new(false),
        )
        .unwrap();
        let path = setup.inbox.join("笔记.md");
        job.planned = Some(Planned {
            path: path.clone(),
            sha256: staged.sha256.clone(),
        });
        store.save(&job).unwrap();
        // 模拟进程结束：临时文件没有机会清理。
        let temporary = staged.leak();
        if renamed {
            fs::rename(&temporary, &path).unwrap();
        }
        assert_eq!(setup.files().len(), 1);
        drop(store);
        for _ in 0..2 {
            let store = setup.store();
            let mut jobs = store.load().unwrap().0;
            run(&store, &mut jobs[0]);
            assert_eq!(setup.files(), ["笔记.md"], "renamed: {renamed}");
            assert_eq!(jobs[0].saved.as_ref(), Some(&path));
        }
    }
}

#[test]
fn a_failed_job_keeps_its_content_until_it_succeeds() {
    let setup = Setup::new();
    let store = setup.store();
    let mut job = setup.accept(&store, "唯一的一份");
    fs::remove_dir(&setup.inbox).unwrap();
    run(&store, &mut job);
    assert_eq!(job.state, State::Failed);
    assert!(job.error.is_some() && store.content(&job.id).exists());

    fs::create_dir(&setup.inbox).unwrap();
    store.retry(&mut job).unwrap();
    run(&store, &mut job);
    assert_eq!(job.state, State::Done);
    let saved = fs::read_to_string(setup.inbox.join("笔记.md")).unwrap();
    assert_eq!(saved, "唯一的一份");
    store.remove(&job).unwrap();
    assert_eq!(setup.files(), ["笔记.md"]);
    assert!(store.load().unwrap().0.is_empty());
}

#[test]
fn cancelling_leaves_no_files() {
    let setup = Setup::new();
    let store = setup.store();
    let mut job = setup.accept(&store, "正文");
    store.run(&mut job, &AtomicBool::new(true)).unwrap();
    assert_eq!((job.state, job.error.as_ref()), (State::Cancelled, None));
    assert!(setup.files().is_empty());
}

#[test]
fn a_second_instance_does_not_take_over_jobs() {
    let setup = Setup::new();
    let first = setup.store();
    setup.accept(&first, "正文");
    let second = setup.store();
    assert!(second.load().unwrap().0.is_empty());
    let mut job = setup.accept(&second, "另一篇");
    run(&second, &mut job);
    assert_eq!(setup.files(), ["笔记.md"]);
}

#[test]
fn records_that_do_not_match_are_reported_and_kept() {
    let setup = Setup::new();
    let store = setup.store();
    let mut job = setup.accept(&store, "正文");
    job.folder = Some("../..".into());
    store.save(&job).unwrap();
    let broken = store.record("ab");
    fs::write(&broken, "{").unwrap();
    let (jobs, errors) = store.load().unwrap();
    assert!(jobs.is_empty() && errors.len() == 2);
    assert!(broken.exists());
}

fn accept_url(setup: &Setup, responses: Vec<Vec<u8>>) -> (Store, Job, Server) {
    let server = serve(responses);
    let mut store = setup.store();
    store.reach = Reach::Local;
    let item = Item {
        name: "链接.md".into(),
        source: Source::Url(server.url.clone()),
    };
    let job = store.accept(&setup.inbox, None, item).unwrap();
    (store, job, server)
}

#[test]
fn a_web_page_is_saved_after_its_link() {
    let setup = Setup::new();
    let ok = page("200 OK", HTML, body().as_bytes());
    let (store, mut job, server) = accept_url(&setup, vec![ok]);
    fs::write(setup.inbox.join("榫卯.md"), "已有的笔记").unwrap();
    run(&store, &mut job);
    assert_eq!(job.state, State::Extracting);
    assert!(server.requests.lock().unwrap().is_empty());
    let link = fs::read_to_string(setup.inbox.join("链接.md")).unwrap();
    assert_eq!(link, format!("<{}>\n", server.url));

    run(&store, &mut job);
    assert_eq!((job.state, &job.error), (State::Done, &None));
    let article = fs::read_to_string(setup.inbox.join("榫卯 (2).md")).unwrap();
    assert!(article.starts_with("# 榫卯\n\n正文") && article.contains(&server.url));
    let existing = fs::read_to_string(setup.inbox.join("榫卯.md")).unwrap();
    assert_eq!(existing, "已有的笔记");
}

#[test]
fn a_failed_page_keeps_its_link_and_retries_only_the_page() {
    let setup = Setup::new();
    let missing = page("404 Not Found", HTML, b"");
    let ok = page("200 OK", HTML, body().as_bytes());
    let (store, mut job, _server) = accept_url(&setup, vec![missing, ok]);
    run(&store, &mut job);
    run(&store, &mut job);
    assert_eq!(job.state, State::Failed);
    let error = job.error.as_ref().unwrap();
    assert!(error.starts_with("已保存链接，正文未抓取"));
    assert_eq!(setup.files(), ["链接.md"]);

    store.retry(&mut job).unwrap();
    run(&store, &mut job);
    assert_eq!(job.state, State::Done);
    assert_eq!(setup.files(), ["榫卯.md", "链接.md"]);

    // 改名之后、记录之前中断。
    job.article = None;
    job.state = State::Extracting;
    run(&store, &mut job);
    assert_eq!(job.state, State::Done);
    assert_eq!(setup.files(), ["榫卯.md", "链接.md"]);
}

#[test]
fn cancelling_a_page_keeps_its_link() {
    let setup = Setup::new();
    let ok = page("200 OK", HTML, body().as_bytes());
    let (store, mut job, _server) = accept_url(&setup, vec![ok]);
    run(&store, &mut job);
    store.run(&mut job, &AtomicBool::new(true)).unwrap();
    assert_eq!(job.state, State::Cancelled);
    assert_eq!(setup.files(), ["链接.md"]);
}
