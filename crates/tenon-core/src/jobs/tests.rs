use super::*;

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
